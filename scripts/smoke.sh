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
    xvfb-run -a -s '-screen 0 1400x960x24' dbus-run-session -- bash scripts/smoke.sh --isolated
    exit
fi
export WINIT_X11_SCALE_FACTOR=1
mkdir "$HOME/Example"
"$KNAVE_FILES_SMOKE_BIN" "$HOME/Example" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
window=$(timeout 20 xdotool search --sync --name 'Knave Files' | head -1)
xdotool windowfocus "$window"
sleep 1
key() { xdotool key --clearmodifiers "$1"; sleep .25; }
expect_file() {
    for _ in {1..50}; do
        if [[ -f $1 ]]; then return; fi
        sleep .1
    done
    echo "Expected $1" >&2
    exit 1
}
key ctrl+k
xdotool type --delay 90 'new file'
key Return
xdotool type --delay 60 'first.txt'
key Return
expect_file "$HOME/Example/first.txt"
key ctrl+z
sleep .5
test ! -e "$HOME/Example/first.txt"
key ctrl+y
expect_file "$HOME/Example/first.txt"
key ctrl+f
xdotool type 'first'
key Return
sleep .5
key Right
key F2
key ctrl+a
xdotool type 'renamed.txt'
key Return
expect_file "$HOME/Example/renamed.txt"
key ctrl+z
expect_file "$HOME/Example/first.txt"
echo 'Window, command palette, search, rename, undo and redo passed'
