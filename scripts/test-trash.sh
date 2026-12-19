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
    xvfb-run -a -s '-screen 0 1400x960x24' dbus-run-session -- bash scripts/test-trash.sh --isolated
    exit
fi
[[ -n ${KNAVE_FILES_SMOKE_BIN:-} && "$HOME" == "$XDG_RUNTIME_DIR" && "$XDG_DATA_HOME" == "$HOME/data" ]] || exit 1
export WINIT_X11_SCALE_FACTOR=1
folder="$HOME/Example"
mkdir "$folder"
file="$folder/a file"
echo original >"$file"
"$KNAVE_FILES_SMOKE_BIN" "$folder" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
window=$(timeout 25 xdotool search --sync --name 'Knave Files' | head -1)
xdotool windowfocus "$window"
sleep 2
key() { xdotool key "$1"; sleep .8; }
echo older >"$file"
gio trash "$file"
echo original >"$file"
sleep .5
key Right
key Delete
test ! -e "$file"
echo external >"$file"
key ctrl+z
grep -qx external "$file"
key Escape
mv "$file" "$HOME/conflict"
key ctrl+z
grep -qx original "$file"
key ctrl+y
test ! -e "$file"
grep -qx older "$XDG_DATA_HOME/Trash/files/a file"
gio trash --list >/dev/null
mv "$XDG_DATA_HOME/Trash/files/a file" "$HOME/older"
mv "$XDG_DATA_HOME/Trash/info/a file.trashinfo" "$HOME/older.trashinfo"
xdotool mousemove 80 208 click 1
sleep .8
xdotool mousemove 350 155 click 1
sleep .8
grep -qx original "$file"
key ctrl+z
test ! -e "$file"
key ctrl+y
grep -qx original "$file"
key ctrl+z
test ! -e "$file"
stored=$(find "$XDG_DATA_HOME/Trash/files" -type f -print -quit)
echo changed >"$stored"
key ctrl+y
test ! -e "$file"
grep -qx changed "$stored"
echo "Trash and Restore undo, redo and conflict checks passed"
