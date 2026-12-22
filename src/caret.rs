//! Finds the text caret of the focused app on Windows, so the panel can open next to it.
use crate::placement::WorkArea;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo, OBJID_CARET};
use windows::core::Interface;

/// The focused app answers these questions itself; a hanging one must not hold up the panel.
const TIMEOUT: Duration = Duration::from_millis(250);

/// The text caret in screen pixels, else the focused input field.
pub fn field() -> Option<WorkArea> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        unsafe {
            // The thread ends right after, which also closes COM for it.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // Classic Win32 apps, Chromium, Firefox and Office have the first, WinUI and WPF only the second.
        let _ = tx.send(accessible_caret(0).or_else(|| automation_caret().ok().flatten()));
    });
    rx.recv_timeout(TIMEOUT).ok().flatten()
}

/// MSAA caret of the window with the keyboard focus in `thread` (0: the foreground thread).
fn accessible_caret(thread: u32) -> Option<WorkArea> {
    unsafe {
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(thread, &mut info).ok()?;
        let hwnd: HWND = if info.hwndCaret.is_invalid() { info.hwndFocus } else { info.hwndCaret };
        if hwnd.is_invalid() {
            return None;
        }
        let mut acc: Option<IAccessible> = None;
        AccessibleObjectFromWindow(hwnd, OBJID_CARET.0 as u32, &IAccessible::IID, &mut acc as *mut _ as *mut _).ok()?;
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        acc?.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(0i32)).ok()?;
        // Apps without a caret report an empty rectangle.
        (h > 0).then_some(WorkArea { x, y, width: w.max(0) as u32, height: h as u32 })
    }
}

fn automation_caret() -> windows::core::Result<Option<WorkArea>> {
    unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let el = uia.GetFocusedElement()?;
        if let Some(r) = text_range(&el).and_then(|r| range_rect(&r)) {
            return Ok(Some(r));
        }
        let kind = el.CurrentControlType()?;
        if ![UIA_EditControlTypeId, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId].contains(&kind) {
            return Ok(None);
        }
        let RECT { left, top, right, bottom } = el.CurrentBoundingRectangle()?;
        Ok((bottom > top).then_some(WorkArea { x: left, y: top, width: (right - left).max(0) as u32, height: (bottom - top) as u32 }))
    }
}

/// The caret, or for older controls the start of the selection, which is the caret if nothing is selected.
fn text_range(el: &IUIAutomationElement) -> Option<IUIAutomationTextRange> {
    unsafe {
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id) {
            let mut active = Default::default();
            if let Ok(r) = p.GetCaretRange(&mut active) {
                return Some(r);
            }
        }
        let p = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
        p.GetSelection().ok()?.GetElement(0).ok()
    }
}

/// First line of the range. An empty range has no rectangle, so it is widened to one character.
fn range_rect(range: &IUIAutomationTextRange) -> Option<WorkArea> {
    unsafe {
        first_rect(range.GetBoundingRectangles().ok()?).or_else(|| {
            range.ExpandToEnclosingUnit(TextUnit_Character).ok()?;
            first_rect(range.GetBoundingRectangles().ok()?)
        })
    }
}

/// Takes ownership of an array of doubles: x, y, width, height per line.
fn first_rect(array: *mut SAFEARRAY) -> Option<WorkArea> {
    if array.is_null() {
        return None;
    }
    unsafe {
        let len = SafeArrayGetUBound(array, 1).unwrap_or(-1) - SafeArrayGetLBound(array, 1).unwrap_or(0) + 1;
        let mut data = std::ptr::null_mut();
        let rect = (len >= 4 && SafeArrayAccessData(array, &mut data).is_ok()).then(|| {
            let r = *(data as *const [f64; 4]);
            let _ = SafeArrayUnaccessData(array);
            r
        });
        let _ = SafeArrayDestroy(array);
        rect.filter(|r| r[3] > 0.0).map(|[x, y, w, h]| WorkArea { x: x as i32, y: y as i32, width: w as u32, height: h as u32 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    #[test]
    fn finds_the_caret_of_an_edit_control() {
        unsafe {
            let class: Vec<u16> = "EDIT\0".encode_utf16().collect();
            let text: Vec<u16> = "hello\0".encode_utf16().collect();
            let hwnd = CreateWindowExW(
                0, class.as_ptr(), text.as_ptr(), WS_POPUP | WS_VISIBLE, 200, 150, 300, 40,
                std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            SetFocus(hwnd);
            // EM_SETSEL: caret behind the text.
            SendMessageW(hwnd, 0x00B1, 5, 5);
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let caret = accessible_caret(GetCurrentThreadId()).expect("no caret");
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut r);
            let mut origin = POINT { x: 0, y: 0 };
            ClientToScreen(hwnd, &mut origin);
            DestroyWindow(hwnd);
            assert!(caret.x > origin.x && caret.x < origin.x + r.right, "{caret:?}");
            assert!(caret.y >= origin.y && caret.y + caret.height as i32 <= origin.y + r.bottom, "{caret:?}");
        }
    }
}
