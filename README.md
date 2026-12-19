# open-clipboard

Clipboard history (like **Win+V**) and an emoji panel (like **Win+.**) written in Rust, for **Windows** and **Linux** (built for KDE Plasma on Wayland, also works on X11). The panel follows the look of the Windows 11 "Emoji and more" panel. The UI is available in English, German, Czech, French, Italian and Japanese (follows the system language, switchable in settings).

## Features

- **History**: text (including HTML formatting) and images; duplicates move to the top; search; pin (📌 survives "Clear all" and restarts; unpinned entries are kept across restarts only if you enable it in the settings); delete; "Paste as text" via the `…` menu on each entry.
- **Emoji panel** on its own shortcut, with tabs like Windows: Home, Emoji, Kaomoji `;-)`, Symbols `Ω` and Clipboard.
- **Type to search**: one search finds emoji, kaomoji and symbols at once (`heart`, `cat`, `party`, `euro`, `arrow` …).
- **Recently used** first, **skin tones** (six).
- Picks are **typed straight into the app you were using**; when inserting emoji **your clipboard is left as it was** (it is restored afterwards).
- Emoji your font can't draw are **hidden** (no empty boxes).
- **Pick several in a row**: Shift+click, right-click or Shift+Enter collects; click/Enter inserts everything.
- **Resizable** panel (grip ◢ bottom right, size is remembered), drag it by the title row.
- Follows the system: **light/dark mode and accent colour** from Windows or KDE Plasma (`kdeglobals`).
- Clipboard history and emoji panel can each be **turned off**; **pick your own shortcuts** (tray icon → Settings → "Change", then press the combination).
- Password managers are respected (KeePass & co. mark secrets; they never enter the history).
- **Tray icon** (Windows notification area, KDE system tray): click to open the history; menu with clipboard, emoji, settings, quit and the version.
- **GIFs from GIPHY** (third tab, like Win+.): trending GIFs, the four "trending now" search terms, search, recently used. Needs your own free API key from [developers.giphy.com](https://developers.giphy.com/); without one the tab links to the settings. A picked GIF is downloaded to the cache folder and pasted as a file (Wayland also offers it as `image/gif`). Powered by GIPHY.
- **GIFs from KLIPY** work the same way when KLIPY is the chosen provider (own key from [partner.klipy.com](https://partner.klipy.com/api-keys); search box reads "Search KLIPY" as KLIPY requires).
- **GIF provider settings**: choose GIPHY or KLIPY and store an API key for each.
- **GIF rate limits and failover**: a maximum number of API requests per provider in a rolling window (default 100 per 60 minutes, set per provider under Settings → GIFs) (kept in `gif_rate_limits.json` across restarts). When the chosen provider is used up or answers HTTP 429, the panel switches to the other one if it has a key and quota left, and back once the window frees up. If both are used up, the panel says when the next request is possible. Switches are logged to stderr. Keys go to the system credential store (Windows Credential Manager; Secret Service on Linux, i.e. KWallet or GNOME Keyring), never into `config.json`.

Keyboard in the panel: arrows select, Enter pastes, Shift+Enter collects / pastes as plain text, Del deletes (with empty search), Ctrl+P pins, Tab switches tabs, Esc closes.

## Windows

Run `open-clipboard.exe`. It takes over Win+V and Win+. (the built-in Windows panel no longer opens while open-clipboard is running).
Autostart: `open-clipboard.exe autostart on` (`off` to remove).

## Linux / CachyOS with KDE Plasma (AppImage)

```sh
chmod +x open-clipboard-x86_64.AppImage
./open-clipboard-x86_64.AppImage autostart on   # optional
./open-clipboard-x86_64.AppImage &
```

On first start Plasma asks twice:

1. **Shortcuts** (Meta+V, Meta+.) – confirm. Plasma already uses Meta+V for Klipper and Meta+. for its emoji selector: in *System Settings → Keyboard → Shortcuts* remove the shortcut from Klipper's "Show clipboard items at mouse position" and from "Emoji Selector", then use tray icon → Settings → "Change in system" in open-clipboard.
2. **"Control input devices"** (for auto-paste) – allow and tick **"Don't ask again"**. After that open-clipboard pastes without asking.

### How Wayland is handled

Wayland lets normal apps neither read other apps' clipboard nor send keystrokes to other windows. open-clipboard therefore uses:

- **Reading**: the `ext-data-control` protocol (KWin 6.4+, newer wlroots) or `wlr-data-control` (Hyprland, Sway, older wlroots) – event driven, no polling, no helper processes.
- **Pasting**: the **RemoteDesktop portal** (xdg-desktop-portal) sends Ctrl+V as keysyms, so it works with any keyboard layout. The one-time permission is kept as a restore token.
- **Fallback**: a virtual keyboard via `/dev/uinput` if the portal is missing or was denied. Your user needs write access to `/dev/uinput` only. Use a dedicated group, **not** `input`: that group can read every keyboard, so any program of yours could log keystrokes.
  ```sh
  sudo groupadd -f uinput
  echo 'KERNEL=="uinput", GROUP="uinput", MODE="0660", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/60-open-clipboard-uinput.rules
  sudo usermod -aG uinput $USER   # then log in again
  ```
  If you added yourself to `input` for an older version of this README and need it for nothing else, undo that with `sudo gpasswd -d $USER input`.
- Without the shortcut portal you can add custom shortcuts in KDE that run `…AppImage toggle` and `…AppImage emoji`.

Pre-authorize without a dialog (Plasma ≥ 6.3):
`flatpak permission-set kde-authorized remote-desktop io.github.open_clipboard yes`

Terminals (Konsole) paste with Ctrl+Shift+V: change "Paste keys" in the settings (tray icon → Settings) if you mostly paste there.

## Commands

```
open-clipboard            start in the background (if already running: show history)
open-clipboard toggle     show/hide clipboard history
open-clipboard emoji      show/hide the emoji panel
open-clipboard settings   open the settings
open-clipboard quit       quit
open-clipboard autostart on|off
```

Settings: `~/.config/open-clipboard/config.json` (Windows: `%APPDATA%\open-clipboard\config.json`), history in `~/.local/share/open-clipboard/`.

## Building

```sh
cargo build --release                 # Linux or Windows natively
./scripts/build-appimage.sh           # dist/open-clipboard-x86_64.AppImage (needs appimagetool)
./scripts/build-windows.sh            # dist/open-clipboard.exe cross-compiled (mingw-w64), packed with UPX if installed
cargo test
```
