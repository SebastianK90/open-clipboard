//! Window placement math and platform helpers for the four positioning modes:
//! Mouse (cursor, default), Centered, Tray (system-tray corner), and Last (remembered).
use crate::config::WindowPosition;
use iced::{Point, window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Which corner of the work area holds the system tray (inferred from taskbar edge on Windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum TrayCorner {
    BottomRight,
    TopRight,
    BottomLeft,
}

/// Computes the top-left window position clamped inside `area`. All inputs are in the same pixel space.
pub fn place_panel(mode: WindowPosition, anchor: Option<(i32, i32)>, area: WorkArea, size: (u32, u32), corner: TrayCorner, margin: i32) -> (i32, i32) {
    let free_x = (i64::from(area.width) - i64::from(size.0)).max(0);
    let free_y = (i64::from(area.height) - i64::from(size.1)).max(0);
    let center = (
        (i64::from(area.x) + free_x / 2) as i32,
        (i64::from(area.y) + free_y / 2) as i32,
    );
    let m = i64::from(margin.max(0));
    let (px, py) = match mode {
        WindowPosition::Centered => center,
        WindowPosition::Mouse | WindowPosition::Last => anchor.unwrap_or(center),
        WindowPosition::Tray => match corner {
            TrayCorner::BottomRight => ((i64::from(area.x) + free_x - m) as i32, (i64::from(area.y) + free_y - m) as i32),
            TrayCorner::TopRight => ((i64::from(area.x) + free_x - m) as i32, (i64::from(area.y) + m) as i32),
            TrayCorner::BottomLeft => ((i64::from(area.x) + m) as i32, (i64::from(area.y) + free_y - m) as i32),
        },
    };
    (
        i64::from(px).clamp(i64::from(area.x), i64::from(area.x) + free_x) as i32,
        i64::from(py).clamp(i64::from(area.y), i64::from(area.y) + free_y) as i32,
    )
}

/// Computes the `iced::window::Position` for opening the main panel according to `mode`.
/// On KDE Wayland, KWin rules handle placement; on X11 and Windows, coordinates are computed here.
pub fn window_position(mode: WindowPosition, saved: Option<Point>) -> window::Position {
    #[cfg(windows)]
    {
        win::window_position(mode, saved)
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return window::Position::Centered;
        }
        x11::window_position(mode, saved)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (mode, saved);
        window::Position::Centered
    }
}

/// Computes the position when auto-reopening after an insert ("Reopen panel after inserting"):
/// always stays at the exact position the panel just closed from when known.
pub fn reopen_position(mode: WindowPosition, last_pos: Option<Point>) -> window::Position {
    if last_pos.is_some() {
        window_position(WindowPosition::Last, last_pos)
    } else {
        window_position(mode, None)
    }
}

/// Queries KDE's `kscreen-doctor -j` for the primary output's logical work area (KWin coordinate
/// space, subtracting the Plasma panel height at the bottom). Used for Wayland `Tray` placement.
#[cfg(target_os = "linux")]
pub fn kde_primary_work_area() -> Option<WorkArea> {
    let out = std::process::Command::new("kscreen-doctor")
        .arg("-j")
        .env("NO_COLOR", "1")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut area = parse_kscreen_primary(&text)?;
    // Reserve room for the standard KDE Plasma bottom taskbar (~44-48px).
    area.height = area.height.saturating_sub(48).max(1);
    Some(area)
}

#[cfg(target_os = "linux")]
pub(crate) fn parse_kscreen_primary(raw: &str) -> Option<WorkArea> {
    let start = raw.find('{')?;
    let val: serde_json::Value = serde_json::from_str(&raw[start..]).ok()?;
    let outputs = val.get("outputs")?.as_array()?;
    let mut best: Option<(u64, WorkArea)> = None;
    for o in outputs {
        if o.get("enabled").and_then(serde_json::Value::as_bool) == Some(false)
            || o.get("connected").and_then(serde_json::Value::as_bool) == Some(false)
        {
            continue;
        }
        let (Some(pos), Some(size)) = (o.get("pos"), o.get("size")) else {
            continue;
        };
        let (Some(x), Some(y), Some(w), Some(h)) = (
            pos.get("x").and_then(serde_json::Value::as_i64),
            pos.get("y").and_then(serde_json::Value::as_i64),
            size.get("width").and_then(serde_json::Value::as_f64),
            size.get("height").and_then(serde_json::Value::as_f64),
        ) else {
            continue;
        };
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let scale = o.get("scale").and_then(serde_json::Value::as_f64).unwrap_or(1.0).clamp(0.5, 4.0);
        // libkscreen's Wayland backend already transposes `size` for rotation, in physical pixels.
        let area = WorkArea {
            x: x as i32,
            y: y as i32,
            width: (w / scale).round().max(1.0) as u32,
            height: (h / scale).round().max(1.0) as u32,
        };
        let prio = o.get("priority").and_then(serde_json::Value::as_u64).unwrap_or(0);
        // Priority 1 is primary in Plasma 6; 0 means unspecified (rank last).
        let rank = if prio > 0 { prio } else { u64::MAX };
        if best.is_none_or(|(b, _)| rank < b) {
            best = Some((rank, area));
        }
    }
    best.map(|(_, a)| a)
}

#[cfg(windows)]
mod win {
    use super::*;
    use iced::Size;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    #[derive(Clone, Copy)]
    struct Req {
        mode: WindowPosition,
        saved: Option<Point>,
    }

    static REQ: Mutex<Option<Req>> = Mutex::new(None);

    fn rect_to_area(r: RECT) -> WorkArea {
        WorkArea {
            x: r.left,
            y: r.top,
            width: (r.right - r.left).max(0) as u32,
            height: (r.bottom - r.top).max(0) as u32,
        }
    }

    fn tray_corner(mon: RECT, work: RECT) -> TrayCorner {
        if work.top > mon.top {
            TrayCorner::TopRight
        } else if work.left > mon.left {
            TrayCorner::BottomLeft
        } else {
            TrayCorner::BottomRight
        }
    }

    fn monitor_info(pt: POINT, flags: u32) -> Option<MONITORINFO> {
        let empty = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, rcMonitor: empty, rcWork: empty, dwFlags: 0 };
        unsafe {
            let h = MonitorFromPoint(pt, flags);
            (!h.is_null() && GetMonitorInfoW(h, &mut mi) != 0).then_some(mi)
        }
    }

    pub fn window_position(mode: WindowPosition, saved: Option<Point>) -> window::Position {
        *REQ.lock().unwrap_or_else(|e| e.into_inner()) = Some(Req { mode, saved });
        window::Position::SpecificWith(|win, screen| {
            let Some(req) = *REQ.lock().unwrap_or_else(|e| e.into_inner()) else {
                return Point::ORIGIN;
            };
            compute(req, win, screen)
        })
    }

    fn compute(req: Req, win: Size, screen: Size) -> Point {
        let Some(prim) = monitor_info(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) else {
            return Point::new(((screen.width - win.width) / 2.0).max(0.0), ((screen.height - win.height) / 2.0).max(0.0));
        };
        let scale = if screen.width > 0.0 {
            let prim_w = (prim.rcMonitor.right - prim.rcMonitor.left).max(1) as f32;
            (prim_w / screen.width).clamp(0.5, 4.0)
        } else {
            1.0
        };
        let cursor = unsafe {
            let mut p = POINT { x: 0, y: 0 };
            (GetCursorPos(&mut p) != 0).then_some(p)
        };
        let (mi, anchor) = match req.mode {
            WindowPosition::Centered => (cursor.and_then(|p| monitor_info(p, MONITOR_DEFAULTTONEAREST)).unwrap_or(prim), None),
            WindowPosition::Mouse => (
                cursor.and_then(|p| monitor_info(p, MONITOR_DEFAULTTONEAREST)).unwrap_or(prim),
                cursor.map(|p| (p.x, p.y)),
            ),
            WindowPosition::Tray => (prim, None),
            WindowPosition::Last => match req.saved {
                Some(s) => {
                    let pt = POINT { x: (s.x * scale).round() as i32, y: (s.y * scale).round() as i32 };
                    (monitor_info(pt, MONITOR_DEFAULTTONEAREST).unwrap_or(prim), Some((pt.x, pt.y)))
                }
                None => (cursor.and_then(|p| monitor_info(p, MONITOR_DEFAULTTONEAREST)).unwrap_or(prim), None),
            },
        };
        let area = rect_to_area(mi.rcWork);
        let corner = tray_corner(mi.rcMonitor, mi.rcWork);
        let size = ((win.width * scale).round().max(1.0) as u32, (win.height * scale).round().max(1.0) as u32);
        let margin = (12.0 * scale).round() as i32;
        let (x, y) = place_panel(req.mode, anchor, area, size, corner, margin);
        Point::new(x as f32 / scale, y as f32 / scale)
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use super::*;
    use std::sync::Mutex;

    #[derive(Clone, Copy)]
    struct Req {
        mode: WindowPosition,
        cursor: Option<(i32, i32)>,
        work_area: Option<WorkArea>,
    }

    static REQ: Mutex<Option<Req>> = Mutex::new(None);

    fn query_x11() -> (Option<(i32, i32)>, Option<WorkArea>) {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::*;
        let Ok((conn, screen)) = x11rb::connect(None) else {
            return (None, None);
        };
        let root = conn.setup().roots[screen].root;
        let cursor = conn.query_pointer(root).ok().and_then(|c| c.reply().ok()).map(|r| (i32::from(r.root_x), i32::from(r.root_y)));
        let work_area = conn
            .intern_atom(false, b"_NET_WORKAREA")
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|a| conn.get_property(false, root, a.atom, AtomEnum::CARDINAL, 0, 4).ok())
            .and_then(|c| c.reply().ok())
            .and_then(|r| {
                let mut v = r.value32()?;
                Some(WorkArea { x: v.next()? as i32, y: v.next()? as i32, width: v.next()?, height: v.next()? })
            })
            .filter(|a| a.width > 0 && a.height > 0);
        (cursor, work_area)
    }

    pub fn window_position(mode: WindowPosition, saved: Option<Point>) -> window::Position {
        match mode {
            WindowPosition::Centered => return window::Position::Centered,
            WindowPosition::Last => return saved.map_or(window::Position::Centered, window::Position::Specific),
            WindowPosition::Mouse | WindowPosition::Tray => {}
        }
        let (cursor, work_area) = query_x11();
        *REQ.lock().unwrap_or_else(|e| e.into_inner()) = Some(Req { mode, cursor, work_area });
        window::Position::SpecificWith(|win, screen| {
            let Some(req) = *REQ.lock().unwrap_or_else(|e| e.into_inner()) else {
                return Point::ORIGIN;
            };
            let area = req.work_area.unwrap_or(WorkArea {
                x: 0,
                y: 0,
                width: screen.width.round().max(1.0) as u32,
                height: (screen.height - if req.mode == WindowPosition::Tray { 48.0 } else { 0.0 }).round().max(1.0) as u32,
            });
            let anchor = if req.mode == WindowPosition::Mouse { req.cursor } else { None };
            let size = (win.width.round().max(1.0) as u32, win.height.round().max(1.0) as u32);
            let (x, y) = place_panel(req.mode, anchor, area, size, TrayCorner::BottomRight, 12);
            Point::new(x as f32, y as f32)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_panel_for_all_four_modes_and_negative_monitors() {
        let area = WorkArea { x: -1920, y: 0, width: 1920, height: 1040 };
        let size = (360, 400);
        // Centered: centered in work area.
        assert_eq!(place_panel(WindowPosition::Centered, Some((-100, 100)), area, size, TrayCorner::BottomRight, 12), (-1140, 320));
        // Mouse: clamped to work area bottom edge.
        assert_eq!(place_panel(WindowPosition::Mouse, Some((-500, 900)), area, size, TrayCorner::BottomRight, 12), (-500, 640));
        // Tray: bottom-right, top-right, and bottom-left taskbar edges.
        assert_eq!(place_panel(WindowPosition::Tray, None, area, size, TrayCorner::BottomRight, 12), (-372, 628));
        assert_eq!(place_panel(WindowPosition::Tray, None, area, size, TrayCorner::TopRight, 12), (-372, 12));
        assert_eq!(place_panel(WindowPosition::Tray, None, area, size, TrayCorner::BottomLeft, 12), (-1908, 628));
        // Last: restores negative coords verbatim, clamps off-screen coords, falls back to center when None.
        assert_eq!(place_panel(WindowPosition::Last, Some((-1700, 120)), area, size, TrayCorner::BottomRight, 12), (-1700, 120));
        assert_eq!(place_panel(WindowPosition::Last, Some((-2500, 999)), area, size, TrayCorner::BottomRight, 12), (-1920, 640));
        assert_eq!(place_panel(WindowPosition::Last, None, area, size, TrayCorner::BottomRight, 12), (-1140, 320));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_kscreen_doctor_primary_output_with_scale_and_offset() {
        let json = r#"{
            "outputs": [
                {"enabled": false, "connected": true, "priority": 1, "pos": {"x": 0, "y": 0}, "size": {"width": 1920, "height": 1080}, "scale": 1.0},
                {"enabled": true, "connected": true, "priority": 2, "pos": {"x": 0, "y": 0}, "size": {"width": 1920, "height": 1080}, "scale": 1.0},
                {"enabled": true, "connected": true, "priority": 1, "pos": {"x": 1920, "y": 0}, "size": {"width": 3840, "height": 2160}, "scale": 1.5}
            ]
        }"#;
        let area = parse_kscreen_primary(json).unwrap();
        assert_eq!(area, WorkArea { x: 1920, y: 0, width: 2560, height: 1440 });
        // Tray placement on primary output (after 48px Plasma taskbar):
        let work = WorkArea { height: area.height - 48, ..area };
        assert_eq!(place_panel(WindowPosition::Tray, None, work, (361, 400), TrayCorner::BottomRight, 12), (4107, 980));
    }
}
