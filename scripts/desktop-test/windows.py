"""Windows side of the desktop test, on the real desktop of a CI runner.

Key presses are injected, and the app's keyboard hook ignores injected keys on purpose. So this covers
the default Win+Alt+V / Win+Alt+. (RegisterHotKey), not taking Win+V / Win+. over from Windows.
The click on the tray icon is posted as the message Windows sends for it, because the icon may be
in the hidden overflow area; menu entries get real mouse clicks.
"""
import ctypes, json, os, subprocess, sys, time
from ctypes import wintypes as w

user32 = ctypes.WinDLL("user32", use_last_error=True)
shell32 = ctypes.WinDLL("shell32")
user32.FindWindowExW.argtypes, user32.FindWindowExW.restype = [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR], w.HWND
user32.GetWindowThreadProcessId.argtypes = [w.HWND, ctypes.POINTER(w.DWORD)]
user32.PostMessageW.argtypes = user32.SendMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user32.SendMessageW.restype = ctypes.c_ssize_t
user32.GetMenuItemCount.argtypes = [w.HMENU]
user32.GetMenuStringW.argtypes = [w.HMENU, w.UINT, w.LPWSTR, ctypes.c_int, w.UINT]
user32.GetMenuItemRect.argtypes = [w.HWND, w.HMENU, w.UINT, ctypes.POINTER(w.RECT)]
user32.keybd_event.argtypes = [w.BYTE, w.BYTE, w.DWORD, ctypes.c_size_t]
user32.mouse_event.argtypes = [w.DWORD, w.DWORD, w.DWORD, w.DWORD, ctypes.c_size_t]

WM_USER_TRAYICON = 6002  # tray-icon crate, src/platform_impl/windows/mod.rs
WM_LBUTTONUP, WM_RBUTTONUP, MN_GETHMENU, MF_BYPOSITION = 0x0202, 0x0205, 0x01E1, 0x0400
VK = {"super": 0x5B, "alt": 0x12, "ctrl": 0x11, "period": 0xBE, "Escape": 0x1B, "Return": 0x0D, "Down": 0x28}
EXTENDED = {"super", "Down"}


class NOTIFYICONIDENTIFIER(ctypes.Structure):
    _fields_ = [("cbSize", w.DWORD), ("hWnd", w.HWND), ("uID", w.UINT), ("guidItem", ctypes.c_byte * 16)]


class Windows:
    clipboard_keys, emoji_keys = "super+alt+v", "super+alt+period"

    def prepare(self, _home, config):
        if not os.environ.get("CI"):
            sys.exit("This test uses the real settings, clipboard and desktop of the user; it only runs in CI.")
        path = os.path.join(os.environ["APPDATA"], "open-clipboard")
        os.makedirs(path, exist_ok=True)
        with open(os.path.join(path, "config.json"), "w") as f:
            json.dump(config, f)

    def start(self, _start, _wait):
        pass

    def app_ready(self, _log):
        return True

    def tray_ready(self, pid):
        """Waits until the taskbar knows the icon, not only until the app has created it."""
        hwnd, owner = None, w.DWORD()
        while owner.value != pid:
            hwnd = user32.FindWindowExW(None, hwnd, "tray_icon_app", None)
            if not hwnd:
                return False
            user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        self.hwnd = hwnd
        for uid in range(10):
            icon = NOTIFYICONIDENTIFIER(hWnd=self.hwnd, uID=uid)
            icon.cbSize = ctypes.sizeof(icon)
            if shell32.Shell_NotifyIconGetRect(ctypes.byref(icon), ctypes.byref(w.RECT())) == 0:
                self.uid = uid
                return True
        return False

    def tray_check(self, _version):
        pass

    def tray_click(self, message=WM_LBUTTONUP):
        user32.PostMessageW(self.hwnd, WM_USER_TRAYICON, self.uid, message)

    def open_menu(self):
        """Right-clicks the icon; returns the menu's window, handle and labels (separators are empty)."""
        self.tray_click(WM_RBUTTONUP)
        for _ in range(50):
            time.sleep(0.1)
            window = user32.FindWindowExW(None, None, "#32768", None)
            menu = window and user32.SendMessageW(window, MN_GETHMENU, 0, 0)
            if menu:
                break
        else:
            raise AssertionError("tray menu did not open")
        labels, text = [], ctypes.create_unicode_buffer(100)
        for i in range(user32.GetMenuItemCount(menu)):
            text.value = ""
            user32.GetMenuStringW(menu, i, text, len(text), MF_BYPOSITION)
            labels.append(text.value)
        time.sleep(0.3)
        return menu, labels

    def tray_labels(self):
        _, labels = self.open_menu()
        self.press("Escape")
        time.sleep(0.5)
        return [label for label in labels if label]

    def menu_click(self, label):
        menu, labels = self.open_menu()
        rect = w.RECT()
        assert user32.GetMenuItemRect(None, menu, labels.index(label), ctypes.byref(rect)), "menu entry has no place"
        user32.SetCursorPos((rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2)
        time.sleep(0.1)
        user32.mouse_event(0x0002, 0, 0, 0, 0)
        user32.mouse_event(0x0004, 0, 0, 0, 0)

    def press(self, combo):
        keys = [(VK.get(k) or ord(k.upper()), 1 if k in EXTENDED else 0) for k in combo.split("+")]
        for vk, ext in keys:
            user32.keybd_event(vk, 0, ext, 0)
            time.sleep(0.02)
        for vk, ext in reversed(keys):
            user32.keybd_event(vk, 0, ext | 2, 0)
            time.sleep(0.02)

    def type_text(self, text):
        for c in text:
            self.press(c)

    def copy(self, text):
        subprocess.run(["clip"], input=text.encode(), check=True)

    def clipboard(self):
        cmd = ["powershell", "-NoProfile", "-Command", "[Console]::Write((Get-Clipboard -Raw))"]
        return subprocess.run(cmd, capture_output=True, timeout=30).stdout.decode()


def target(out):
    """The app the user is in: a text field that writes its content to a file on every change."""
    import tkinter
    root = tkinter.Tk()
    root.title("target")
    text = tkinter.StringVar()

    def changed(*_):
        with open(out, "w", encoding="utf-8") as f:
            f.write(text.get())

    text.trace_add("write", changed)
    entry = tkinter.Entry(root, textvariable=text)
    entry.pack()
    entry.bind("<FocusIn>", lambda _: open(out, "a").close())  # tells the test it is ready
    root.after(500, lambda: (root.focus_force(), entry.focus_set()))
    root.mainloop()
