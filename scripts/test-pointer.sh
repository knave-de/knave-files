#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1-} != --isolated ]]; then
    cargo build --locked
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    export KNAVE_FILES_BIN="${CARGO_TARGET_DIR:-target}/debug/knave-files"
    export XDG_RUNTIME_DIR="$tmp" XDG_STATE_HOME="$tmp/state" XDG_DATA_HOME="$tmp/data" HOME="$tmp"
    unset WAYLAND_DISPLAY KNAVE_SOCKET KNAVE_SESSION
    xvfb-run -a -s '-screen 0 1400x960x24' dbus-run-session -- bash scripts/test-pointer.sh --isolated
    exit
fi
export WINIT_X11_SCALE_FACTOR=1
d=$(mktemp -d "$HOME/test.XXXXXX")
mkdir "$d/Dest"
touch "$d"/{A,B,C,D}
"$KNAVE_FILES_BIN" "$d" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
window=$(timeout 35 xdotool search --sync --name 'Knave Files' | head -1)
xdotool windowfocus "$window"
sleep 2
click_item() {
    xdotool mousemove "$1" 108 click 1
    sleep .35
}
drag_items() {
    xdotool mousemove 400 108 mousedown 1
    sleep .25
    xdotool mousemove 370 108
    sleep .25
    xdotool mousemove 265 108
    sleep .25
    xdotool mouseup 1
    sleep 1
}
click_item 400
xdotool keydown ctrl
click_item 660
drag_items
xdotool keyup ctrl
test -f "$d/Dest/A" && test -f "$d/Dest/C" && test -f "$d/A" && test ! -e "$d/Dest/B" || exit 2
xdotool key ctrl+z
sleep 1
test ! -e "$d/Dest/A"
click_item 400
xdotool keydown shift
click_item 660
xdotool keydown ctrl
drag_items
xdotool keyup ctrl keyup shift
for file in A B C; do
    test "$(readlink "$d/Dest/$file")" = "$d/$file"
done
test ! -e "$d/Dest/D"
echo 'Ctrl selection, range selection, copy, undo and link drag passed'
