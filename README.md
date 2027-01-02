# open-clipboard

A fast, lightweight clipboard history (**Win+Alt+V** on Windows / **Meta+V** on Linux) and emoji picker (**Win+Alt+.** on Windows / **Meta+.** on Linux) written in Rust for **Windows** and **Linux** (KDE Plasma Wayland, GNOME 48+ Wayland, and Cinnamon/X11).

Styled after the Windows 11 *"Emoji and more"* panel, with native light/dark mode, system accent colors, and UI support for **8 languages** (English, German, Czech, French, Italian, Japanese, Turkish, and Spanish).

---

## Table of Contents

- [Features](#features)
- [Keyboard Shortcuts](#keyboard-shortcuts)
- [System Tray](#system-tray)
- [Settings](#settings)
- [GIFs (GIPHY & KLIPY)](#gifs-giphy--klipy)
- [Installation & Quick Start](#installation--quick-start)
- [Wayland — How It Works](#wayland--how-it-works)
- [CLI Commands & File Locations](#cli-commands--file-locations)
- [Security](#security)
- [Building from Source](#building-from-source)
- [Credits](#credits)

---

## Features

### Clipboard History
- Stores **text** (including HTML formatting) and **images**; duplicate copies move back to the top.
- **Pin** important entries (`📌`) so they survive *"Clear all"* and restarts. Unpinned entries stay in memory only unless you enable persistence in Settings.
- **Search**, **delete**, or **"Paste as plain text"** via the `…` menu on each item.
- **Password manager aware**: secrets marked by KeePass, Bitwarden, etc. are never recorded.

### Emoji, GIF, Kaomoji & Symbols Panel
- Six tabs matching Windows 11: **Home**, **Emoji**, **GIF**, **Kaomoji** `;-)`, **Symbols** `Ω`, and **Clipboard**.
- **Unified search** across emoji, kaomoji, and symbols (`heart`, `cat`, `party`, `euro`, `arrow`, …) in English and in the UI language, with localized tooltips.
- **Recently used** section, **6 skin tones**, and **remembers your last tab, category, and scroll position** when reopened.
- **Missing glyphs hidden** automatically (no empty tofu boxes).
- **Flags on Windows & Linux**: includes a bundled Noto Color Emoji flag atlas on Windows so flags display cleanly inside the picker. *(Note: Windows' system font Segoe UI Emoji omits country flags, so apps like Notepad or Notepad++ display two-letter country codes like `DE`, while apps with their own emoji sets such as Discord, Slack, Telegram, WhatsApp, or Firefox render the full flag.)*

### Smart Insertion & Look-and-Feel
- **Auto-paste** types picks directly into the previously focused app and **restores your original clipboard** after inserting an emoji.
- **Multi-pick**: `Shift+Click`, right-click, or `Shift+Enter` collects multiple items; a normal click or `Enter` inserts them all at once.
- **Resizable & movable**: drag the title bar to move or the bottom-right corner (`◢`) to resize; window size (and position on KDE/X11/Windows) is remembered.
- **System-native theme**: follows light/dark mode and accent color from Windows, KDE Plasma (`kdeglobals`), and Cinnamon / GTK (`gsettings`, incl. Mint-Y / Mint-L accents).

---

## Keyboard Shortcuts

Inside the panel:

| Key | Action |
| --- | --- |
| `↑` `↓` `←` `→` | Navigate items |
| `Enter` | Insert / paste selected item |
| `Shift+Enter` | Collect multiple items (emoji) / Paste as plain text (clipboard) |
| `Ctrl+P` | Pin or unpin selected clipboard entry |
| `Del` | Delete selected clipboard entry (when search box is empty) |
| `Tab` | Switch tabs |
| `Esc` | Close panel |

---

## System Tray

`open-clipboard` runs quietly in the background and lives in your system tray (Windows notification area or Linux StatusNotifierItem on KDE Plasma, Cinnamon, or GNOME with AppIndicator extension).

- **First-run notice**: the very first time you launch `open-clipboard`, a centered welcome dialog lets you know it runs in the background and can be reached via the tray icon.
- **Left-click** on the tray icon opens the clipboard history.
- **Right-click** opens the tray menu:
  - Current version (`open-clipboard x.y.z`)
  - **Open clipboard**
  - **Open emoji**
  - **Settings**
  - **Quit**

*(On minimal Linux desktops without a tray host, the app continues working normally via global shortcuts and CLI commands.)*

---

## Settings

Open Settings in any of three ways:
1. **Tray icon → Settings**
2. Click the **gear icon (`⚙`)** on the far right of the main clipboard tab bar *(shown in the main clipboard view, hidden in the emoji-only picker)*
3. Run `open-clipboard settings`

| Section | Options |
| --- | --- |
| **General** | **Start automatically at login** (same as `autostart on`). |
| **Panels** | Enable or disable **Clipboard history** and the **Emoji / Kaomoji / Symbol panel** independently. |
| **Shortcuts** | Customize both global shortcuts (*Change*, then press your combination; it needs Ctrl, Alt or Win unless it is a function key). On Wayland, *"Change in system"* opens your desktop's shortcut dialog. |
| **Paste** | Toggle **Auto-paste** into the previous app, toggle **Reopen panel after inserting** *(off by default)*, choose **Paste keys** (`ctrl+v`, `ctrl+shift+v` for terminals, or `shift+insert`), and on Wayland re-request paste permission if needed. |
| **History** | Toggle **Keep history after restart** *(off by default; pinned items are always kept)* and set **Max. entries** for unpinned items. |
| **Appearance** | Choose the UI **Language** (*Auto* follows your system language; supports English, German, Czech, French, Italian, Japanese, Turkish, Spanish) and **Window position** (*Input field* by default, called *Active window* on Linux; *Mouse position*, *Centered*, *System tray*, or *Last position*). Theme and accent color follow the OS automatically. |
| **GIFs** | Pick the primary provider (**GIPHY** or **KLIPY**), save or delete API keys (stored in your OS keyring), and configure per-provider **Max. requests** and **Time window**. |

---

## GIFs (GIPHY & KLIPY)

The GIF tab shows trending GIFs, four *"Trending now"* search pills, a search bar, and your recently used GIFs. Picking a GIF downloads it to the cache folder and pastes it as a file (on Wayland it is also offered as `image/gif`).

- **API keys**: bring your own free key from [developers.giphy.com](https://developers.giphy.com/) or [partner.klipy.com](https://partner.klipy.com/api-keys). Add it under **Settings → GIFs**. Keys are stored in **Windows Credential Manager** or the Linux **Secret Service** (KWallet / GNOME Keyring) — never in `config.json`.
- **Rate limits**: configurable per provider (default: `100` requests per `60` minutes, rolling window persisted across restarts). Current usage is shown directly in the GIF tab.
- **Automatic failover**: if the primary provider hits its rate limit or returns HTTP 429, `open-clipboard` seamlessly switches to the other configured provider until quota is available again.

---

## Installation & Quick Start

Download the latest release from the [Releases page](https://github.com/SebastianK90/open-clipboard/releases).

### Windows

1. Run `open-clipboard.exe`. Default shortcuts are **`Win+Alt+V`** (clipboard history) and **`Win+Alt+.`** (emoji panel), so they do not conflict with Windows' built-in `Win+V` / `Win+.` panels. You can change them to any other combination anytime in **Settings → Shortcuts**.
2. *(Optional)* Enable autostart in **Settings → General**, or on the command line:
   ```cmd
   open-clipboard.exe autostart on
   ```
   *(Use `autostart off` to remove it.)*

### Linux (AppImage — KDE Plasma, GNOME 48+, Cinnamon / X11)

```sh
chmod +x open-clipboard-x86_64.AppImage
./open-clipboard-x86_64.AppImage autostart on   # optional
./open-clipboard-x86_64.AppImage &
```

#### KDE Plasma (Wayland)
On the first run under KDE Plasma, you will see two one-time system prompts:
1. **Global shortcuts** (`Meta+V`, `Meta+.`) — confirm. Since Plasma binds those by default to Klipper and its built-in Emoji Selector, remove the conflicting bindings in *System Settings → Keyboard → Shortcuts* (Klipper *"Show clipboard items at mouse position"* and *"Emoji Selector"*), then click **Settings → Change in system** in `open-clipboard`.
2. **Input permission ("Control input devices")** — allow and tick **"Don't ask again"** so auto-paste works silently from then on.

#### GNOME 48+ (Wayland)
1. **Remote Desktop & Clipboard permission**: on first run, enable both **Allow Remote Interaction** and **Allow Clipboard Access**, tick **Remember This Selection**, and click **Share**.
2. **System tray icon**: GNOME does not ship a system tray by default — install and enable the AppIndicator extension (e.g. `sudo apt install gnome-shell-extension-appindicator`, log out/in, then `gnome-extensions enable appindicatorsupport@rgcjonas.gmail.com`).
3. **Freeing `Super+V` and `Super+.`**: GNOME Shell binds `Super+V` to the notification list (`Super+M` also opens it) and IBus binds `Super+.` to its inline emoji input. To use both defaults with `open-clipboard`:
   ```sh
   gsettings set org.gnome.shell.keybindings toggle-message-tray "['<Super>m']"
   gsettings set org.freedesktop.ibus.panel.emoji hotkey "[]"
   ```
   *(Alternatively, customize the shortcuts in GNOME Settings → Keyboard.)*
4. **Window position**: standard Wayland forbids apps from setting their own coordinates; unlike KDE KWin, GNOME Mutter does not expose per-app placement rules, so GNOME controls where the panel opens.

---

## Wayland — How It Works

For security reasons, Wayland does not allow ordinary apps to read another app's clipboard or send keystrokes to other windows. Instead of workarounds, `open-clipboard` uses the standard Wayland desktop interfaces:

1. **Reading the clipboard** — uses the native Wayland data-control protocol on KDE/wlroots (event-driven, no polling), and automatically falls back to the **XDG Clipboard portal** on GNOME Mutter.
2. **Auto-pasting** — uses the desktop's **RemoteDesktop portal** to send `Ctrl+V`. Your desktop asks for permission once; tick *"Don't ask again"* / *"Remember This Selection"* and it is remembered via a restore token.
3. **Global shortcuts** — uses the desktop's **GlobalShortcuts portal**, so you can manage shortcuts right in your system settings.

<details>
<summary>Advanced / Fallback options (compositors without portals, <code>/dev/uinput</code>, terminals)</summary>

- **Pre-authorize auto-paste without a dialog (KDE Plasma ≥ 6.3):**
  ```sh
  flatpak permission-set kde-authorized remote-desktop io.github.open_clipboard yes
  ```
- **Manual shortcuts (if your desktop lacks the GlobalShortcuts portal):**
  Bind custom desktop shortcuts to `open-clipboard-x86_64.AppImage toggle` and `open-clipboard-x86_64.AppImage emoji`.
- **Pasting into terminals (e.g. Konsole):**
  Terminals use `Ctrl+Shift+V` to paste. If you paste into terminals frequently, switch **Paste keys** under **Settings → Paste**.
- **Fallback virtual keyboard (`/dev/uinput`):**
  If the RemoteDesktop portal is unavailable or denied, `open-clipboard` can fall back to `/dev/uinput`. Grant write access via a dedicated `uinput` group — **never** add yourself to the `input` group (which can read all physical keystrokes):
  ```sh
  sudo groupadd -f uinput
  echo 'KERNEL=="uinput", GROUP="uinput", MODE="0660", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/60-open-clipboard-uinput.rules
  sudo usermod -aG uinput $USER   # log out and back in
  ```
  If you previously joined the `input` group for an older version and do not need it elsewhere, remove it with `sudo gpasswd -d $USER input`.

</details>

---

## CLI Commands & File Locations

```text
open-clipboard                 Start in the background (if already running: show history)
open-clipboard toggle          Show/hide clipboard history
open-clipboard emoji           Show/hide the emoji panel
open-clipboard settings        Open Settings
open-clipboard quit            Quit the running instance
open-clipboard autostart on|off
open-clipboard debug on|off    Write a debug log (also applies to a running instance)
```

| Purpose | Linux | Windows |
| --- | --- | --- |
| Configuration | `~/.config/open-clipboard/config.json` | `%APPDATA%\open-clipboard\config.json` |
| History & tokens | `~/.local/share/open-clipboard/` | `%APPDATA%\open-clipboard\` |
| GIF cache | `~/.cache/open-clipboard/gifs/` | `%LOCALAPPDATA%\open-clipboard\gifs\` |
| Debug log | `~/.local/share/open-clipboard/debug.log` | `%APPDATA%\open-clipboard\debug.log` |

If `config.json` is invalid (for example a typo after editing it by hand), the app starts with default settings and keeps your file as `config.json.bak`. Fix it, quit the app, and rename it back.

If `history.bin` ever can't be read (for example after a Windows profile restore), it is kept as `history.bin.bak-<time>` in the history folder (the two newest are kept). Rename it back to `history.bin` to try again.

### Debug log

If something doesn't work, turn on the debug log and reproduce the problem:

```text
open-clipboard debug on     # takes effect immediately, also in a running instance
open-clipboard debug off
```

> [!IMPORTANT]
> **Linux:** the log is **not** in the config folder. `~/.config/open-clipboard/debug` is only an empty switch file; the log is `~/.local/share/open-clipboard/debug.log`.
> **Windows:** both sit in `%APPDATA%\open-clipboard\`; the log is `debug.log` (the empty `debug` file is the switch).

Each line carries the milliseconds since start. The log never contains clipboard content, typed text (search, API keys) or key presses; it restarts when it grows past 10 MiB. Setting `OC_DEBUG=1` instead logs to the terminal (stderr) for one run.

---

## Security

Clipboard managers handle sensitive data. `open-clipboard` includes password-manager exclusion, OS credential-store integration, Windows DPAPI history encryption, strict file/socket permissions, HTTPS-only GIF fetching, and bounded media decoding.

See [**SECURITY.md**](SECURITY.md) for the full list of security measures and how to report vulnerabilities.

---

## Building from Source

```sh
cargo build --release           # Native build (Linux or Windows)
cargo test                      # Run test suite
./scripts/build-appimage.sh     # Build dist/open-clipboard-x86_64.AppImage (requires appimagetool)
./scripts/build-windows.sh      # Cross-compile dist/open-clipboard.exe (requires mingw-w64; uses UPX if installed)
```

---

## Credits

- **Emoji names & annotations**: [Unicode CLDR](https://cldr.unicode.org/), © Unicode, Inc., licensed under the [Unicode License v3](https://www.unicode.org/license.txt).
- **Windows flag icons**: derived from [Google Noto Color Emoji](https://github.com/googlefonts/noto-emoji) (Apache License 2.0).
- **Windows category icons**: rendered from Windows' built-in system icon font (not bundled).
