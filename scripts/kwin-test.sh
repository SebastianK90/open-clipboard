#!/usr/bin/env bash
# Runs open-clipboard under a headless KWin (kwin_wayland --virtual) and checks that it starts,
# opens its panel and records the clipboard. Portal features (shortcuts, auto-paste) are not covered.
# Usage: dbus-run-session -- scripts/kwin-test.sh path/to/open-clipboard
# Needs kwin_wayland, wl-clipboard and foot (the focused app). Uses a throwaway HOME, so it never touches real history.
set -euo pipefail
BIN="$(readlink -f "$1")"
export HOME="$(mktemp -d)" XDG_RUNTIME_DIR="$(mktemp -d)"
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share"
chmod 700 "$XDG_RUNTIME_DIR"
LOG="$HOME/app.log"
# Keep unpinned items on disk so the test can check that the copied text was recorded.
mkdir -p "$XDG_CONFIG_HOME/open-clipboard"
# reopen_after_insert makes the app log where KWin put its panel.
echo '{"persist_history": true, "reopen_after_insert": true, "welcomed": true}' > "$XDG_CONFIG_HOME/open-clipboard/config.json"
fail() { echo "FAIL: $*"; echo "--- app log"; cat "$LOG" || true; echo "--- kwin log"; cat "$HOME/kwin.log" || true; exit 1; }

# A plain copy drops the file capabilities that containers refuse to exec.
cp "$(command -v kwin_wayland)" "$HOME/kwin_wayland"
"$HOME/kwin_wayland" --virtual --no-lockscreen --width 1280 --height 800 --socket wayland-oc > "$HOME/kwin.log" 2>&1 &
trap 'kill $(jobs -p) 2>/dev/null; pkill -x wl-copy 2>/dev/null || true' EXIT
for _ in $(seq 30); do [ -S "$XDG_RUNTIME_DIR/wayland-oc" ] && break; sleep 1; done
[ -S "$XDG_RUNTIME_DIR/wayland-oc" ] || fail "KWin did not start"
export WAYLAND_DISPLAY=wayland-oc
unset DISPLAY
export XDG_CURRENT_DESKTOP=KDE

# The app the user is in: a window in the top left corner, away from the mouse.
cat > "$XDG_CONFIG_HOME/kwinrulesrc" <<RULE
[General]
count=1
rules=foot

[foot]
Description=foot
position=100,60
positionrule=2
size=400,500
sizerule=2
wmclass=foot
wmclassmatch=1
RULE

OC_DEBUG=1 "$BIN" > "$LOG" 2>&1 &
PID=$!
sleep 8
kill -0 "$PID" 2>/dev/null || fail "app exited during startup"
foot sleep 600 > "$HOME/foot.log" 2>&1 &
FOOT=$!
sleep 2
echo "ok: app is running under KWin"

MARK="oc-ci-$RANDOM$RANDOM"
wl-copy "$MARK" < /dev/null > /dev/null 2>&1
sleep 3
[ "$(wl-paste --no-newline)" = "$MARK" ] || fail "wl-copy could not set the clipboard"

"$BIN" toggle
sleep 3
kill -0 "$PID" 2>/dev/null || fail "app exited after opening the panel"
sed -n '/Toggle(Clipboard)/,$p' "$LOG" | grep -q "Opened" || fail "panel window did not open"
echo "ok: panel opened"
# KWin's virtual mouse rests in the middle of the screen, outside of foot: centered over foot
# (at about 120,110; foot rounds its size to whole characters, so a few pixels differ by font).
grep -Eq "captured \(1[0-2][0-9], (9[0-9]|1[01][0-9])\)" "$LOG" || fail "panel did not open over the focused window"
echo "ok: panel opened over the focused window"

"$BIN" toggle
sleep 1
kill "$FOOT"
sleep 1
"$BIN" toggle
sleep 3
# No window left: next to the mouse. KWin 5 rests it at y 399 (upper half, panel below it),
# KWin 6 at y 400 (lower half, panel above it).
grep "captured" "$LOG" | tail -n 1 | grep -Eq "captured \(6[34][0-9], (400|0)\)" || fail "panel did not open at the mouse"
echo "ok: panel opened at the mouse"

"$BIN" quit
for _ in $(seq 20); do kill -0 "$PID" 2>/dev/null || break; sleep 1; done
kill -0 "$PID" 2>/dev/null && fail "app did not quit"
grep -aq "$MARK" "$XDG_DATA_HOME/open-clipboard/history.bin" || fail "clipboard text was not recorded"
echo "ok: clipboard recorded"
echo "--- app log"; cat "$LOG"
