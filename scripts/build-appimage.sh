#!/usr/bin/env bash
# Builds dist/open-clipboard-x86_64.AppImage. Needs appimagetool in PATH or $APPIMAGETOOL.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
APPDIR=target/AppDir
rm -rf "$APPDIR" && mkdir -p "$APPDIR/usr/bin"
cp target/release/open-clipboard "$APPDIR/usr/bin/"
cp packaging/io.github.open_clipboard.desktop packaging/io.github.open_clipboard.svg "$APPDIR/"
cp packaging/io.github.open_clipboard.svg "$APPDIR/.DirIcon"
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
exec "$(dirname "$(readlink -f "$0")")/usr/bin/open-clipboard" "$@"
RUN
chmod +x "$APPDIR/AppRun"
mkdir -p dist
ARCH=x86_64 "${APPIMAGETOOL:-appimagetool}" --appimage-extract-and-run "$APPDIR" dist/open-clipboard-x86_64.AppImage 2>/dev/null \
  || ARCH=x86_64 "${APPIMAGETOOL:-appimagetool}" "$APPDIR" dist/open-clipboard-x86_64.AppImage
