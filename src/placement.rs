//! Window placement math and platform helpers for the positioning modes:
//! Focus (focused input, default), Mouse (cursor), Centered, Tray (system-tray corner), and Last (remembered).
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

/// What had the focus when the panel was requested, in screen pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Focus {
    /// Text caret, or the input field around it.
    pub field: Option<WorkArea>,
    pub window: Option<WorkArea>,
    pub cursor: Option<(i32, i32)>,
}

impl Focus {
    /// The field, else the mouse while it is in the focused window (most likely clicked there).
    /// A field taller than `max_height` is a whole document and says nothing about the caret.
    fn anchor(&self, max_height: u32) -> Option<WorkArea> {
        self.field.filter(|f| f.height <= max_height).or_else(|| {
            self.cursor
                .filter(|&(x, y)| {
                    self.window.is_none_or(|w| x >= w.x && y >= w.y && x < w.x + w.width as i32 && y < w.y + w.height as i32)
                })
                .map(|(x, y)| WorkArea { x, y, width: 0, height: 0 })
        })
    }

    /// Picks the monitor to open on.
    fn point(&self) -> Option<(i32, i32)> {
        self.anchor(u32::MAX).map(|a| (a.x, a.y)).or_else(|| self.window.map(center_of))
    }
}

fn center_of(r: WorkArea) -> (i32, i32) {
    (r.x + r.width as i32 / 2, r.y + r.height as i32 / 2)
}

/// Opens below the focused input, or above it in the lower half of the screen; without a known
/// input centered over the focused window. src/kwin-focus.js does the same for KDE Wayland.
pub fn place_at_focus(focus: Focus, area: WorkArea, size: (u32, u32), gap: i32) -> (i32, i32) {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let pos = match focus.anchor(area.height / 3) {
        Some(a) if center_of(a).1 >= center_of(area).1 => Some((a.x, a.y - gap - h)),
        Some(a) => Some((a.x, a.y + a.height as i32 + gap)),
        None => focus.window.map(|r| (center_of(r).0 - w / 2, center_of(r).1 - h / 2)),
    };
    // Same clamping (and centering without any anchor) as a remembered position.
    place_panel(WindowPosition::Last, pos, area, size, TrayCorner::BottomRight, 0)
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
        WindowPosition::Focus | WindowPosition::Mouse | WindowPosition::Last => anchor.unwrap_or(center),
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
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, GetWindowRect};

    #[derive(Clone, Copy)]
    struct Req {
        mode: WindowPosition,
        saved: Option<Point>,
        focus: Focus,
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
        // Asked now, while the target app still has the focus.
        let focus = if mode == WindowPosition::Focus { focus() } else { Focus::default() };
        *REQ.lock().unwrap_or_else(|e| e.into_inner()) = Some(Req { mode, saved, focus });
        window::Position::SpecificWith(|win, screen| {
            let Some(req) = *REQ.lock().unwrap_or_else(|e| e.into_inner()) else {
                return Point::ORIGIN;
            };
            compute(req, win, screen)
        })
    }

    fn cursor_pos() -> Option<POINT> {
        let mut p = POINT { x: 0, y: 0 };
        (unsafe { GetCursorPos(&mut p) } != 0).then_some(p)
    }

    fn focus() -> Focus {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let window = unsafe {
            let h = GetForegroundWindow();
            (!h.is_null() && GetWindowRect(h, &mut r) != 0).then(|| rect_to_area(r))
        };
        let focus = Focus { field: crate::caret::field(), window, cursor: cursor_pos().map(|p| (p.x, p.y)) };
        if crate::debug::on() {
            eprintln!("[placement] {}ms {focus:?}", crate::debug::ms());
        }
        focus
    }

    /// Scale of the monitor showing `mi`; the panel gets this one, not the primary monitor's.
    fn monitor_scale(mi: &MONITORINFO) -> Option<f32> {
        let (mut x, mut y) = (0, 0);
        let pt = POINT { x: mi.rcMonitor.left, y: mi.rcMonitor.top };
        let ok = unsafe { GetDpiForMonitor(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y) } == 0;
        (ok && x > 0).then_some(x as f32 / 96.0)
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
        let cursor = cursor_pos();
        let (mi, anchor) = match req.mode {
            WindowPosition::Centered => (cursor.and_then(|p| monitor_info(p, MONITOR_DEFAULTTONEAREST)).unwrap_or(prim), None),
            WindowPosition::Mouse => (
                cursor.and_then(|p| monitor_info(p, MONITOR_DEFAULTTONEAREST)).unwrap_or(prim),
                cursor.map(|p| (p.x, p.y)),
            ),
            WindowPosition::Focus => (
                req.focus.point().and_then(|(x, y)| monitor_info(POINT { x, y }, MONITOR_DEFAULTTONEAREST)).unwrap_or(prim),
                None,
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
        let own = monitor_scale(&mi).unwrap_or(scale);
        let size = ((win.width * own).round().max(1.0) as u32, (win.height * own).round().max(1.0) as u32);
        let margin = (12.0 * own).round() as i32;
        let (x, y) = if req.mode == WindowPosition::Focus {
            place_at_focus(req.focus, area, size, margin)
        } else {
            place_panel(req.mode, anchor, area, size, corner, margin)
        };
        Point::new(x as f32 / scale, y as f32 / scale)
    }
}

/// X11: everything in screen pixels, except `saved` and the result of `compute`.
#[cfg(target_os = "linux")]
mod x11 {
    use super::*;
    use iced::Size;
    use std::sync::Mutex;

    #[derive(Clone, Debug)]
    pub(super) struct Req {
        pub mode: WindowPosition,
        pub saved: Option<Point>,
        pub focus: Focus,
        /// The primary monitor first; winit measures the position from its corner, in its scale.
        pub monitors: Vec<WorkArea>,
        /// Spans all monitors, without the panels at the edges.
        pub work_area: Option<WorkArea>,
    }

    static REQ: Mutex<Option<Req>> = Mutex::new(None);

    /// The monitors as winit lists them: the primary one, else the first, comes first.
    fn monitors(conn: &impl x11rb::connection::Connection, root: u32) -> Option<Vec<WorkArea>> {
        use x11rb::protocol::randr::ConnectionExt as _;
        let crtcs = conn.randr_get_screen_resources_current(root).ok()?.reply().ok()?.crtcs;
        let primary = conn.randr_get_output_primary(root).ok()?.reply().ok()?.output;
        let mut found: Vec<_> = crtcs
            .iter()
            .filter_map(|c| conn.randr_get_crtc_info(*c, x11rb::CURRENT_TIME).ok()?.reply().ok())
            .filter(|c| c.width > 0 && c.height > 0 && !c.outputs.is_empty())
            .map(|c| (c.outputs[0] != primary, WorkArea { x: c.x.into(), y: c.y.into(), width: c.width.into(), height: c.height.into() }))
            .collect();
        found.sort_by_key(|m| m.0);
        Some(found.into_iter().map(|m| m.1).collect())
    }

    fn query_x11(mode: WindowPosition, saved: Option<Point>) -> Req {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::*;
        let mut req = Req { mode, saved, focus: Focus::default(), monitors: Vec::new(), work_area: None };
        let Ok((conn, screen)) = x11rb::connect(None) else {
            return req;
        };
        let root = conn.setup().roots[screen].root;
        req.monitors = monitors(&conn, root).unwrap_or_default();
        req.focus.cursor = conn.query_pointer(root).ok().and_then(|c| c.reply().ok()).map(|r| (i32::from(r.root_x), i32::from(r.root_y)));
        req.work_area = conn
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
        req.focus.window = conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|a| conn.get_property(false, root, a.atom, AtomEnum::WINDOW, 0, 1).ok())
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32()?.next())
            .filter(|w| *w != 0)
            .and_then(|w| {
                let g = conn.get_geometry(w).ok()?.reply().ok()?;
                let p = conn.translate_coordinates(w, root, 0, 0).ok()?.reply().ok()?;
                Some(WorkArea { x: p.dst_x.into(), y: p.dst_y.into(), width: g.width.into(), height: g.height.into() })
            });
        req
    }

    pub fn window_position(mode: WindowPosition, saved: Option<Point>) -> window::Position {
        if mode == WindowPosition::Centered || (mode == WindowPosition::Last && saved.is_none()) {
            return window::Position::Centered;
        }
        *REQ.lock().unwrap_or_else(|e| e.into_inner()) = Some(query_x11(mode, saved));
        window::Position::SpecificWith(|win, screen| match &*REQ.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(req) => compute(req, win, screen),
            None => Point::ORIGIN,
        })
    }

    fn distance((x, y): (i32, i32), a: &WorkArea) -> i64 {
        let d = |p: i32, start: i32, len: u32| i64::from(p) - i64::from(p).clamp(i64::from(start), i64::from(start) + i64::from(len) - 1);
        d(x, a.x, a.width).pow(2) + d(y, a.y, a.height).pow(2)
    }

    fn overlap(a: WorkArea, b: WorkArea) -> Option<WorkArea> {
        let (x, y) = (a.x.max(b.x), a.y.max(b.y));
        let width = (a.x + a.width as i32).min(b.x + b.width as i32) - x;
        let height = (a.y + a.height as i32).min(b.y + b.height as i32) - y;
        (width > 0 && height > 0).then_some(WorkArea { x, y, width: width as u32, height: height as u32 })
    }

    /// Position relative to the primary monitor, in logical points, as winit expects it. `win` is the
    /// panel's and `screen` the primary monitor's logical size.
    /// shortcut: one scale for all monitors (true with Xft.dpi set, as desktops do); ask winit per monitor if that matters.
    pub(super) fn compute(req: &Req, win: Size, screen: Size) -> Point {
        let whole = WorkArea { x: 0, y: 0, width: screen.width.round().max(1.0) as u32, height: screen.height.round().max(1.0) as u32 };
        let primary = req.monitors.first().copied().unwrap_or(whole);
        let scale = if screen.width > 0.0 { primary.width as f32 / screen.width } else { 1.0 };
        let px = |v: f32| (v * scale).round() as i32;
        let anchor = match req.mode {
            WindowPosition::Mouse => req.focus.cursor,
            WindowPosition::Last => req.saved.map(|s| (px(s.x), px(s.y))),
            _ => None,
        };
        let point = if req.mode == WindowPosition::Focus { req.focus.point() } else { anchor };
        let monitor = point.and_then(|p| req.monitors.iter().min_by_key(|m| distance(p, m))).copied().unwrap_or(primary);
        let mut area = req.work_area.and_then(|w| overlap(monitor, w)).unwrap_or(monitor);
        if req.work_area.is_none() && req.mode == WindowPosition::Tray {
            area.height = area.height.saturating_sub(px(48.0) as u32).max(1);
        }
        let size = (px(win.width).max(1) as u32, px(win.height).max(1) as u32);
        let (x, y) = if req.mode == WindowPosition::Focus {
            place_at_focus(req.focus, area, size, px(12.0))
        } else {
            place_panel(req.mode, anchor, area, size, TrayCorner::BottomRight, px(12.0))
        };
        Point::new((x - primary.x) as f32 / scale, (y - primary.y) as f32 / scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_opens_below_the_input_and_above_it_in_the_lower_half() {
        let area = WorkArea { x: 0, y: 0, width: 1920, height: 1040 };
        let place = |f: Focus| place_at_focus(f, area, (360, 400), 12);
        let field = |x, y, height| Focus { field: Some(WorkArea { x, y, width: 2, height }), ..Default::default() };
        assert_eq!(place(field(300, 200, 20)), (300, 232));
        assert_eq!(place(field(300, 900, 20)), (300, 488));
        // Exactly at the middle counts as the lower half; the right edge keeps the panel on screen.
        assert_eq!(place(field(1900, 510, 20)), (1560, 98));
        assert_eq!(place(field(300, 509, 20)), (300, 541));

        // No caret: the mouse if it is in the focused window, else centered over that window.
        let window = Some(WorkArea { x: 1000, y: 100, width: 800, height: 600 });
        assert_eq!(place(Focus { field: None, window, cursor: Some((1100, 650)) }), (1100, 238));
        assert_eq!(place(Focus { field: None, window, cursor: Some((10, 10)) }), (1220, 200));
        // A document filling the window is no usable field.
        let doc = Some(WorkArea { x: 1000, y: 130, width: 800, height: 570 });
        assert_eq!(place(Focus { field: doc, window, cursor: Some((10, 10)) }), (1220, 200));
        assert_eq!(place(Focus::default()), (780, 320));
    }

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
    fn x11_positions_follow_the_scale_and_stay_on_a_monitor() {
        use iced::Size;
        let area = |x, y, width, height| WorkArea { x, y, width, height };
        let at = |mode, saved: Option<(f32, f32)>, cursor, monitors: &[WorkArea], work_area, scale: f32| {
            let saved = saved.map(|(x, y)| Point::new(x, y));
            let req = x11::Req { mode, saved, focus: Focus { cursor, ..Default::default() }, monitors: monitors.to_vec(), work_area };
            let screen = Size::new(monitors[0].width as f32 / scale, monitors[0].height as f32 / scale);
            let p = x11::compute(&req, Size::new(360.0, 400.0), screen);
            (p.x, p.y)
        };
        use WindowPosition::{Last, Mouse, Tray};
        let one = [area(0, 0, 2560, 1600)];
        // The mouse at pixel 600,100 is the point 300,50 at scale 2, whatever the mode that uses it.
        assert_eq!(at(Mouse, None, Some((600, 100)), &one, None, 2.0), (300.0, 50.0));
        assert_eq!(at(WindowPosition::Focus, None, Some((600, 100)), &one, None, 2.0), (300.0, 62.0));
        // The panel is twice as large in pixels: bottom right corner, above a taskbar of 80 pixels.
        assert_eq!(at(Tray, None, None, &one, Some(area(0, 0, 2560, 1520)), 2.0), (1280.0 - 360.0 - 12.0, 760.0 - 400.0 - 12.0));
        // Remembered positions stay as they are, unless their monitor is gone.
        assert_eq!(at(Last, Some((100.0, 50.0)), None, &one, None, 2.0), (100.0, 50.0));
        assert_eq!(at(Last, Some((5000.0, 5000.0)), None, &one, None, 1.0), (2200.0, 1200.0));
        // Primary monitor on the right: positions count from its corner.
        let two = [area(1920, 0, 2560, 1440), area(0, 0, 1920, 1080)];
        assert_eq!(at(Mouse, None, Some((2000, 100)), &two, None, 1.0), (80.0, 100.0));
        assert_eq!(at(Last, Some((100.0, 900.0)), None, &two, None, 1.0), (100.0 - 1920.0, 680.0));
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
