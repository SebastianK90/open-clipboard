"""Linux side of the desktop test: X11 (Xvfb + Openbox) and Wayland (headless sway).

X11:     key presses come from xdotool, the app grabs its shortcuts and pastes by itself.
Wayland: DBus plays the desktop portal (GlobalShortcuts, RemoteDesktop) and says yes to every
         request; the real permission dialogs are not covered.
Needs python3-gi, gir1.2-gtk-3.0 and dbus, plus xvfb openbox xdotool xclip libxkbcommon-x11-0
or sway wtype wl-clipboard.
"""
import json, os, subprocess, threading
import gi
from gi.repository import Gio, GLib

PORTAL = "/org/freedesktop/portal/desktop"
XML = """<node>
<interface name="org.kde.StatusNotifierWatcher">
  <method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
  <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
  <property name="ProtocolVersion" type="i" access="read"/>
</interface>
<interface name="org.freedesktop.host.portal.Registry">
  <method name="Register"><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/></method>
</interface>
<interface name="org.freedesktop.portal.RemoteDesktop">
  <method name="CreateSession"><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  <method name="SelectDevices"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  <method name="Start"><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  <method name="NotifyKeyboardKeysym"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="in"/></method>
  <property name="AvailableDeviceTypes" type="u" access="read"/>
  <property name="version" type="u" access="read"/>
</interface>
<interface name="org.freedesktop.portal.GlobalShortcuts">
  <method name="CreateSession"><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  <method name="BindShortcuts"><arg type="o" direction="in"/><arg type="a(sa{sv})" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  <signal name="Activated"><arg type="o"/><arg type="s"/><arg type="t"/><arg type="a{sv}"/></signal>
  <property name="version" type="u" access="read"/>
</interface>
<interface name="test.Shortcut">
  <method name="Activate"><arg type="s" direction="in"/></method>
</interface>
</node>"""


class DBus:
    """The tray and the portal of a desktop, as far as the app uses them."""

    def __init__(self):
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.tray_item = self.app = self.shortcuts_session = None
        self.held, self.keys = set(), []
        for iface in Gio.DBusNodeInfo.new_for_xml(XML).interfaces:
            path = "/StatusNotifierWatcher" if "kde" in iface.name else PORTAL
            self.bus.register_object(path, iface, self.call, self.prop, None)
        for name in ["org.kde.StatusNotifierWatcher", "org.freedesktop.portal.Desktop"]:
            Gio.bus_own_name_on_connection(self.bus, name, Gio.BusNameOwnerFlags.NONE, None, None)
        threading.Thread(target=GLib.MainLoop().run, daemon=True).start()

    def prop(self, _bus, _sender, _path, _iface, name):
        return {
            "IsStatusNotifierHostRegistered": GLib.Variant("b", True),
            "ProtocolVersion": GLib.Variant("i", 0),
            "AvailableDeviceTypes": GLib.Variant("u", 1),
            "version": GLib.Variant("u", 1),
        }[name]

    def call(self, _bus, sender, _path, iface, method, params, inv):
        args = params.unpack()
        if method == "RegisterStatusNotifierItem":
            # Either a bus name, or an object path of the sender.
            self.tray_item = (sender, args[0]) if args[0].startswith("/") else (args[0], "/StatusNotifierItem")
        elif method == "Activate":
            # The app only listens to its own session, sent to it alone like the real portal does.
            self.bus.emit_signal(self.app, PORTAL, "org.freedesktop.portal.GlobalShortcuts", "Activated",
                                 GLib.Variant("(osta{sv})", (self.shortcuts_session, args[0], 0, {})))
        elif method == "NotifyKeyboardKeysym":
            self.key(args[2], args[3] == 1)
        elif method != "Register":
            return self.request(sender, iface, method, args, inv)
        inv.return_value(None)

    def request(self, sender, iface, method, args, inv):
        """Portal methods answer with a Request object that later emits the Response."""
        options = args[-1]
        who = sender[1:].replace(".", "_")
        result = {}
        if method == "CreateSession":
            session = f"{PORTAL}/session/{who}/{options['session_handle_token']}"
            result["session_handle"] = GLib.Variant("s", session)
            if iface.endswith("GlobalShortcuts"):
                self.app, self.shortcuts_session = sender, session
        elif method == "Start":
            result = {"devices": GLib.Variant("u", 1), "restore_token": GLib.Variant("s", "test")}
        elif method == "BindShortcuts":
            bound = []
            for id_, opts in args[1]:
                trigger = opts["preferred_trigger"]
                combo = trigger.replace("LOGO", "Mod4").replace("CTRL", "Ctrl").replace("ALT", "Mod1").replace("SHIFT", "Shift")
                subprocess.run(["swaymsg", "bindsym", combo, "exec", "dbus-send --session --type=method_call "
                                f"--dest=org.freedesktop.portal.Desktop {PORTAL} test.Shortcut.Activate string:{id_}"], check=True, stdout=subprocess.DEVNULL)
                bound.append((id_, {"description": GLib.Variant("s", opts["description"]), "trigger_description": GLib.Variant("s", trigger)}))
            result["shortcuts"] = GLib.Variant("a(sa{sv})", bound)
        request = f"{PORTAL}/request/{who}/{options['handle_token']}"
        inv.return_value(GLib.Variant("(o)", (request,)))
        self.bus.emit_signal(sender, request, "org.freedesktop.portal.Request", "Response", GLib.Variant("(ua{sv})", (0, result)))

    def key(self, sym, down):
        """Passes a whole chord on to the focused window once all of its keys are released."""
        name = {0xFFE3: "ctrl", 0xFFE1: "shift", 0xFF63: "Insert"}.get(sym) or chr(sym)
        flag = "m" if name in ("ctrl", "shift") else "p"
        self.keys += ["-" + (flag.upper() if down else flag), name]
        (self.held.add if down else self.held.discard)(name)
        if not self.held:
            subprocess.Popen(["wtype", *self.keys])
            self.keys = []

    def ask(self, path, iface, method, args=None):
        return self.bus.call_sync(self.tray_item[0], path, iface, method, args, None, Gio.DBusCallFlags.NONE, 5000, None).unpack()

    def tray_prop(self, name):
        return self.ask(self.tray_item[1], "org.freedesktop.DBus.Properties", "Get", GLib.Variant("(ss)", ("org.kde.StatusNotifierItem", name)))[0]

    def tray_click(self):
        self.ask(self.tray_item[1], "org.kde.StatusNotifierItem", "Activate", GLib.Variant("(ii)", (0, 0)))

    def tray_menu(self):
        """label -> id, in menu order (separators have no label)."""
        _, (_, _, items) = self.ask(self.tray_prop("Menu"), "com.canonical.dbusmenu", "GetLayout", GLib.Variant("(iias)", (0, -1, [])))
        return {props["label"]: id_ for id_, props, _ in items if props.get("label")}

    def menu_click(self, label):
        self.ask(self.tray_prop("Menu"), "com.canonical.dbusmenu", "Event",
                 GLib.Variant("(isvu)", (self.tray_menu()[label], "clicked", GLib.Variant("i", 0), 0)))


class Linux:
    clipboard_keys, emoji_keys = "super+v", "super+period"

    def prepare(self, home, config):
        """Everything lives in a throwaway HOME, so real settings and history are never touched."""
        os.environ.update(HOME=home, XDG_RUNTIME_DIR=home, XDG_CONFIG_HOME=f"{home}/.config", XDG_DATA_HOME=f"{home}/.local/share",
                          XDG_CURRENT_DESKTOP="test", XDG_SESSION_TYPE=self.session, NO_AT_BRIDGE="1", GTK_IM_MODULE="gtk-im-context-simple")
        for v in ("DISPLAY", "WAYLAND_DISPLAY"):
            os.environ.pop(v, None)
        os.makedirs(f"{home}/.config/open-clipboard")
        with open(f"{home}/.config/open-clipboard/config.json", "w") as f:
            json.dump(config, f)

    def tray_ready(self, _pid):
        return self.dbus.tray_item

    def tray_check(self, version):
        assert self.dbus.tray_prop("Title") == version, "tray title"
        w, h, pixels = self.dbus.tray_prop("IconPixmap")[0]
        assert w > 0 and len(pixels) == w * h * 4 and any(pixels), "tray icon has no picture"

    def tray_click(self):
        self.dbus.tray_click()

    def tray_labels(self):
        return list(self.dbus.tray_menu())

    def menu_click(self, label):
        try:
            self.dbus.menu_click(label)
        except GLib.Error:
            if label != "Quit":  # the app may be gone before it could answer
                raise

    def copy(self, text):
        # The tools stay in the background to serve the text, so they must not keep our output open.
        subprocess.run(self.copy_cmd, input=text.encode(), check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def clipboard(self):
        return subprocess.run(self.paste_cmd, capture_output=True, timeout=5).stdout.decode()


class X11(Linux):
    session = "x11"
    copy_cmd, paste_cmd = ["xclip", "-selection", "clipboard"], ["xclip", "-selection", "clipboard", "-o"]

    def start(self, start, wait):
        os.environ["DISPLAY"] = ":97"
        start("Xvfb", ":97", "-screen", "0", "1280x800x24")
        wait("Xvfb starts", lambda: os.path.exists("/tmp/.X11-unix/X97"))
        start("openbox")
        self.dbus = DBus()

    def app_ready(self, _log):
        return True

    def press(self, combo):
        subprocess.run(["xdotool", "key", combo], check=True)

    def type_text(self, text):
        subprocess.run(["xdotool", "type", text], check=True)


class Wayland(Linux):
    session = "wayland"
    copy_cmd, paste_cmd = ["wl-copy"], ["wl-paste", "--no-newline"]

    def start(self, start, wait):
        home = os.environ["HOME"]
        os.environ.update(WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_RENDERER="pixman", SWAYSOCK=f"{home}/sway.sock")
        with open(f"{home}/sway.conf", "w") as f:
            f.write("xwayland disable\n")
        start("sway", "-c", f"{home}/sway.conf")
        wait("sway starts", lambda: os.path.exists(f"{home}/wayland-1") and os.path.exists(f"{home}/sway.sock"))
        os.environ["WAYLAND_DISPLAY"] = "wayland-1"
        # Without a keyboard that stays, windows would lose the focus after every wtype call.
        start("wtype", "-s", "3600000", "-k", "Shift_L")
        self.dbus = DBus()

    def app_ready(self, log):
        return "GlobalShortcuts bound" in log and "RemoteDesktop started" in log

    def press(self, combo):
        *mods, key = combo.replace("super", "logo").split("+")
        subprocess.run(["wtype", *sum((["-M", m] for m in mods), []), "-k", key, *sum((["-m", m] for m in mods), [])], check=True)

    def type_text(self, text):
        subprocess.run(["wtype", text], check=True)


def target(out):
    """The app the user is in: a text field that writes its content to a file on every change."""
    gi.require_version("Gdk", "3.0")
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gdk, Gtk

    def key(entry, event):
        # GTK's own Ctrl+V looks the key up in an outdated keymap, as every wtype call brings a new one.
        if event.keyval == Gdk.KEY_v and event.state & Gdk.ModifierType.CONTROL_MASK:
            entry.paste_clipboard()
            return True

    win, entry = Gtk.Window(title="target"), Gtk.Entry()
    entry.connect("changed", lambda e: open(out, "w").write(e.get_text()))
    entry.connect("key-press-event", key)
    entry.connect("focus-in-event", lambda *_: open(out, "a").close())  # tells the test it is ready
    win.add(entry)
    win.show_all()
    Gtk.main()
