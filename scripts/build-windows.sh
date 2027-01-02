#!/usr/bin/env bash
# Cross-builds dist/open-clipboard.exe from Linux (needs mingw-w64 and the rust target).
# On Windows itself simply run: cargo build --release
set -euo pipefail
cd "$(dirname "$0")/.."
rustup target add x86_64-pc-windows-gnu
cargo build --release --locked --target x86_64-pc-windows-gnu
mkdir -p dist && cp target/x86_64-pc-windows-gnu/release/open-clipboard.exe dist/
ls -l dist/open-clipboard.exe
# Pack with UPX when installed (about 3.7 MB -> 1.2 MB).
if command -v upx >/dev/null; then upx -q --best --lzma dist/open-clipboard.exe >/dev/null; fi
ls -l dist/open-clipboard.exe
