#!/usr/bin/env bash
# Smoke test: start the app, check it is still running after a few seconds, then quit it over IPC.
# Usage: scripts/smoke-test.sh path/to/open-clipboard[.exe]
set -euo pipefail
BIN="$1"
LOG="$(mktemp)"
"$BIN" --version
"$BIN" > "$LOG" 2>&1 &
PID=$!
sleep 10
if ! kill -0 "$PID" 2>/dev/null; then
  echo "App exited during startup:"; cat "$LOG"; exit 1
fi
"$BIN" quit
for _ in $(seq 20); do
  kill -0 "$PID" 2>/dev/null || { echo "App started and quit cleanly."; cat "$LOG"; exit 0; }
  sleep 1
done
echo "App did not quit:"; cat "$LOG"; kill "$PID"; exit 1
