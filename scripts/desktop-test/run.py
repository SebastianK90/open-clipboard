#!/usr/bin/python3
"""End-to-end test of the tray icon, the global shortcuts and auto-paste in a real window system.

Linux:   dbus-run-session -- scripts/desktop-test/run.py x11|wayland path/to/open-clipboard
Windows: python scripts/desktop-test/run.py windows path/to/open-clipboard.exe   (CI only, uses the real desktop)

linux.py and windows.py click, type and list what they need and what they leave out.
"""
import os, re, shutil, subprocess, sys, tempfile, time

sys.stdout.reconfigure(encoding="utf-8")
if sys.argv[1] == "windows" or sys.platform == "win32":
    from windows import Windows as Desktop, target
else:
    from linux import Wayland, X11, target
    Desktop = X11 if sys.argv[1] == "x11" else Wayland


def read(path):
    if not os.path.exists(path):
        return ""
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def wait(what, check, timeout=15):
    end = time.time() + timeout
    while not (result := check()):
        if time.time() > end:
            raise AssertionError(f"{what} (waited {timeout} s)")
        time.sleep(0.1)
    return result


def ok(what):
    print("ok:", what, flush=True)


def main(binary):
    binary, desktop, home, procs = os.path.abspath(binary), Desktop(), tempfile.mkdtemp(), []
    log, typed, other = (os.path.join(home, n) for n in ("app.log", "typed", "other.log"))

    def start(*cmd, out=other):
        with open(out, "a") as f:
            procs.append(subprocess.Popen(cmd, stdout=f, stderr=subprocess.STDOUT))
        return procs[-1]

    def logs(what, pattern, action, *args):
        """Runs `action` and waits for `pattern` in what the app logs from then on."""
        before = len(read(log))
        action(*args)
        wait(what, lambda: re.search(pattern, read(log)[before:], re.S))
        time.sleep(0.7)  # let the window get the focus
        ok(what)

    def pasted(what, text):
        wait(f"{what}: {text!r} arrives in the text field", lambda: read(typed) == text)
        ok(what)

    try:
        os.environ["OC_DEBUG"] = "1"
        desktop.prepare(home, {"language": "en", "welcomed": True})
        desktop.start(start, wait)
        start(sys.executable, os.path.abspath(__file__), "target", typed)
        # A window that comes up later would take the focus away from the panel.
        wait("text field has the focus", lambda: os.path.exists(typed), 30)
        app = start(binary, out=log)

        wait("tray icon registers", lambda: desktop.tray_ready(app.pid), 30)
        version = subprocess.run([binary, "--version"], capture_output=True, check=True).stdout.decode().strip()
        desktop.tray_check(version)
        labels = desktop.tray_labels()
        assert labels == [version, "Open clipboard", "Open emoji", "Settings", "Quit"], f"tray menu: {labels}"
        ok("tray icon and menu")
        wait("shortcuts and input permission", lambda: desktop.app_ready(read(log)))

        logs("tray click opens the clipboard panel", r"Toggle\(Clipboard\).*Opened", desktop.tray_click)
        logs("tray click closes it again", r"Toggle\(Clipboard\).*Closed", desktop.tray_click)
        logs("tray menu opens the emoji panel", r"Toggle\(Emoji\).*Opened", desktop.menu_click, "Open emoji")
        logs("Escape closes the emoji panel", "Closed", desktop.press, "Escape")
        logs("tray menu opens the settings", r"App\(Settings\).*Opened", desktop.menu_click, "Settings")
        logs("Escape closes the settings", "Closed", desktop.press, "Escape")

        for text in ("first entry", "second entry"):
            desktop.copy(text)
            time.sleep(1)  # the app does not log what it records
        logs("shortcut opens the clipboard panel", r"Toggle\(Clipboard\).*Opened", desktop.press, desktop.clipboard_keys)
        desktop.press("Down")
        desktop.press("Return")
        pasted("picked entry is pasted", "first entry")

        logs("shortcut opens the emoji panel", r"Toggle\(Emoji\).*Opened", desktop.press, desktop.emoji_keys)
        desktop.type_text("rocket")
        time.sleep(0.5)
        desktop.press("Return")
        pasted("picked emoji is pasted", "first entry🚀")
        wait("clipboard is restored after the emoji", lambda: desktop.clipboard() == "first entry")
        ok("clipboard is restored after the emoji")

        desktop.menu_click("Quit")
        wait("tray menu quits the app", lambda: app.poll() is not None)
        assert app.returncode == 0, f"exit code {app.returncode}"
        ok("tray menu quits the app")
    except Exception as e:
        print(f"FAIL: {e!r}\n--- text field\n{read(typed)}\n--- app log\n{read(log)}\n--- other logs\n{read(other)}")
        sys.exit(1)
    finally:
        for p in reversed(procs):
            p.terminate()
        shutil.rmtree(home, ignore_errors=True)


if sys.argv[1] == "target":
    target(sys.argv[2])
else:
    main(sys.argv[2])
