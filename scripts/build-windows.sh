#!/usr/bin/env bash
# Cross-builds dist/open-clipboard.exe from Linux (needs mingw-w64 and the rust target).
# On Windows itself simply run: cargo build --release
set -euo pipefail
cd "$(dirname "$0")/.."
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
mkdir -p dist && cp target/x86_64-pc-windows-gnu/release/open-clipboard.exe dist/
# Pack to well under 2 MB when UPX is installed (unpacks itself in memory at start).
if command -v upx >/dev/null; then upx -q --best --lzma dist/open-clipboard.exe >/dev/null; fi
ls -l dist/open-clipboard.exe
