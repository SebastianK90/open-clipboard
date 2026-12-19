# open-clipboard

Zwischenablage-Verlauf (wie **Win+V**) und Emoji-Panel (wie **Win+.**) in Rust – für **Windows** und **Linux** (getestet für KDE Plasma unter Wayland, läuft auch unter X11).

## Funktionen

- **Verlauf**: Texte (inkl. HTML-Formatierung) und Bilder, Duplikate wandern nach oben, Suche, Anheften (📌 bleibt bei „Alle löschen“ und nach Neustart), Löschen, „Als reinen Text einfügen“.
- **Emoji-Panel** auf eigenem Kürzel, Umschalten zwischen 📋 und ☺ (plus Kaomoji `(ツ)` und Symbole `Ω`).
- **Tippen zum Suchen** – eine Suche findet Emoji, Kaomoji und Symbole gleichzeitig (`heart`, `cat`, `party`, `euro`, `pfeil` …).
- **Zuletzt verwendet** zuerst, **Hauttöne** (6 Stufen).
- Auswahl wird **direkt in die vorherige App eingefügt**; beim Emoji-Einfügen bleibt **deine Zwischenablage unverändert** (sie wird danach wiederhergestellt).
- Emoji, die deine Schrift nicht darstellen kann, werden **ausgeblendet** (keine leeren Kästchen).
- **Mehrere nacheinander**: Umschalt+Klick, Rechtsklick oder Umschalt+Enter sammelt, Klick/Enter fügt alles ein.
- Panel **frei skalierbar** (Ecke ◢ unten rechts, Größe wird gemerkt), oben am Reiterbalken verschiebbar.
- **6 Farbpaletten**, Hell/Dunkel, optionaler **Glas-Look**.
- Zwischenablage-Verlauf und Emoji-Panel **einzeln abschaltbar**, **eigene Tastenkürzel** (⚙ → „Ändern“ und Kombination drücken).
- Passwort-Manager werden respektiert (KeePass & Co. markieren Geheimnisse; die landen nicht im Verlauf).

Tastatur im Panel: Pfeiltasten wählen, Enter einfügen, Umschalt+Enter sammeln/als Text, Entf löscht (bei leerer Suche), Strg+P heftet an, Tab wechselt den Reiter, Esc schließt.

## Windows

`open-clipboard.exe` starten. Win+V und Win+. werden übernommen (der Windows-eigene Verlauf/Emoji-Dialog öffnet sich dann nicht mehr, solange open-clipboard läuft).
Autostart: `open-clipboard.exe autostart on` (aus: `off`).

## Linux / CachyOS mit KDE Plasma (AppImage)

```sh
chmod +x open-clipboard-x86_64.AppImage
./open-clipboard-x86_64.AppImage autostart on   # optional
./open-clipboard-x86_64.AppImage &
```

Beim ersten Start fragt Plasma zweimal:

1. **Tastenkürzel** (Meta+V, Meta+.) – bestätigen. Plasma belegt Meta+V schon mit Klipper und Meta+. mit dem Emoji-Auswähler: in *Systemeinstellungen → Tastatur → Kurzbefehle* bei Klipper „Zwischenablage-Einträge an Mausposition anzeigen“ und beim „Emoji-Auswahl“ das Kürzel entfernen, dann in open-clipboard ⚙ → „Im System ändern“.
2. **„Eingabegeräte steuern“** (für Auto-Paste) – erlauben und **„Nicht erneut fragen“** anhaken. Danach fügt open-clipboard ohne Rückfrage ein.

### Warum das unter Wayland so gelöst ist

Wayland erlaubt normalen Programmen weder fremde Zwischenablagen mitzulesen noch Tastendrücke an andere Fenster zu schicken. open-clipboard nutzt deshalb:

- **Mitlesen**: das Protokoll `wlr-data-control` (KWin, Hyprland, Sway …) – ereignisgesteuert, kein Polling, keine Hilfsprozesse.
- **Einfügen**: das **RemoteDesktop-Portal** (xdg-desktop-portal) sendet Strg+V als Tastensymbol, also unabhängig vom Tastaturlayout. Die einmalige Erlaubnis wird als Wiederherstellungs-Token gespeichert.
- **Fallback**: ein virtuelles Keyboard über `/dev/uinput`, falls das Portal fehlt oder abgelehnt wurde. Dafür braucht dein Benutzer Schreibrechte:
  ```sh
  echo 'KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/60-open-clipboard-uinput.rules
  sudo usermod -aG input $USER   # danach neu anmelden
  ```
- Ohne Portal-Kürzel kannst du in den KDE-Kurzbefehlen auch einfach Befehle anlegen: `…AppImage toggle` und `…AppImage emoji`.

Alternativ ohne Dialog vorab erlauben (Plasma ≥ 6.3):
`flatpak permission-set kde-authorized remote-desktop io.github.open_clipboard yes`

Terminals (Konsole) fügen mit Strg+Umschalt+V ein: in ⚙ „Einfüge-Tasten“ umstellen, falls du vor allem dort einfügst.

## Befehle

```
open-clipboard            startet im Hintergrund (läuft es schon: Verlauf öffnen)
open-clipboard toggle     Verlauf öffnen/schließen
open-clipboard emoji      Emoji-Panel öffnen/schließen
open-clipboard quit       beenden
open-clipboard autostart on|off
```

Einstellungen: `~/.config/open-clipboard/config.json` (Windows: `%APPDATA%\open-clipboard\config.json`), Verlauf in `~/.local/share/open-clipboard/`.

## Bauen

```sh
cargo build --release                 # Linux oder Windows nativ
./scripts/build-appimage.sh           # dist/open-clipboard-x86_64.AppImage (braucht appimagetool)
./scripts/build-windows.sh            # dist/open-clipboard.exe per Cross-Compile (mingw-w64)
cargo test
```
