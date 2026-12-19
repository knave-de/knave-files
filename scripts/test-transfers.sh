#!/usr/bin/env bash
# Exercise the actual GPU window in a disposable X11 session.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1-} != --isolated ]]; then
    cargo build --locked
    export KNAVE_FILES_SMOKE_BIN="${CARGO_TARGET_DIR:-target}/debug/knave-files"
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    export XDG_RUNTIME_DIR="$tmp" XDG_STATE_HOME="$tmp/state" XDG_DATA_HOME="$tmp/data" HOME="$tmp"
    unset WAYLAND_DISPLAY KNAVE_SOCKET KNAVE_SESSION
    xvfb-run -a -s '-screen 0 1400x960x24' dbus-run-session -- bash scripts/test-transfers.sh --isolated
    exit
fi
export WINIT_X11_SCALE_FACTOR=1
folder="$HOME/Example"
mkdir -p "$folder" "$XDG_STATE_HOME/knave-files"
echo one >"$folder/A"
echo two >"$folder/B"
# Keep both workers in the publication queue while exercising their controls.
exec 9>"$XDG_STATE_HOME/knave-files/operations.lock"
flock 9
"$KNAVE_FILES_SMOKE_BIN" "$folder" 9>&- &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
window=$(timeout 25 xdotool search --sync --name 'Knave Files' | head -1)
xdotool windowfocus "$window"
sleep 2
for x in 270 402; do
    xdotool mousemove "$x" 110 click 1
    sleep .3
    xdotool key ctrl+c
    sleep .3
    xdotool key ctrl+v
    sleep .6
done
test "$(find "$folder" -name '.knave-copy-*' | wc -l)" = 2
xdotool mousemove 945 562 click 1
sleep .6
test "$(find "$folder" -name '.knave-copy-*' | wc -l)" = 1
flock -u 9
sleep .8
grep -qx two "$folder/Copy of B"
test ! -e "$folder/Copy of A"
xdotool key ctrl+z
sleep .6
test ! -e "$folder/Copy of B"
echo 'Concurrent copy, independent cancellation and undo passed'
