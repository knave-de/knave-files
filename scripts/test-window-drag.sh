#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1-} != --isolated ]]; then
    cargo build --locked
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    export XDG_RUNTIME_DIR="$tmp" HOME="$tmp" KNAVE_FILES_BIN="${CARGO_TARGET_DIR:-target}/debug/knave-files"
    xvfb-run -a -s '-screen 0 1700x1000x24' dbus-run-session -- bash scripts/test-window-drag.sh --isolated
    exit
fi
unset WAYLAND_DISPLAY KNAVE_SOCKET KNAVE_SESSION KNAVE_OVERVIEW_SERVICE

export KNAVE_CONFIG=$XDG_RUNTIME_DIR/config.toml XDG_CONFIG_HOME=$XDG_RUNTIME_DIR/config XDG_CACHE_HOME=$XDG_RUNTIME_DIR/cache XDG_DATA_HOME=$XDG_RUNTIME_DIR/data XDG_STATE_HOME=$XDG_RUNTIME_DIR/state LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=2 WGPU_BACKEND=gl
printf '[session]\nbackend="winit"\nrestart_on_failure=false\n[portal]\nenabled=false\n' >"$KNAVE_CONFIG"
knave session start >"$HOME/desktop.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
for i in {1..100}; do
 for d in "$XDG_RUNTIME_DIR"/wayland-*;do if test -S "$d";then export WAYLAND_DISPLAY="${d##*/}"; break 2;fi;done;sleep .2
done
: "${WAYLAND_DISPLAY:?nested display unavailable}"
sleep 2
w=$(xdotool search --name . |head -1)
xdotool windowsize "$w" 1600 900 windowfocus "$w"
export KNAVE_SOCKET="$XDG_RUNTIME_DIR/knave/desktop-$WAYLAND_DISPLAY.sock"
wait_window() {
    for _ in {1..150}; do
        if knave windows | grep -Fq "Knave Files | $HOME/$1"; then
            sleep 1
            return
        fi
        sleep .2
    done
    cat "$HOME/"*.log >&2
    exit 1
}
dir="$HOME"
mkdir "$dir"/{Source,Target}
echo Hello >"$dir/Source/Example file.txt"
echo Hi >"$dir/Source/Other.txt"
"$KNAVE_FILES_BIN" "$dir/Source" >"$HOME/src.log" 2>&1 &
wait_window Source
"$KNAVE_FILES_BIN" "$dir/Target" >"$HOME/dst.log" 2>&1 &
wait_window Target
xdotool mousemove 290 193; sleep .3; xdotool click 1; sleep .3; xdotool key ctrl+a; sleep .3
xdotool mousedown 1; sleep .3
for x in 315 380 500 660 760 800 830 875 950 1100 1200;do xdotool mousemove "$x" 210;sleep .12;done
sleep .3;xdotool mouseup 1;sleep 1
for _ in {1..40}; do
    [[ -f "$dir/Target/Other.txt" && -f "$dir/Target/Example file.txt" ]] && break
    sleep .1
done
test ! -e "$dir/Source/Example file.txt"
test ! -e "$dir/Source/Other.txt"
grep -qx Hello "$dir/Target/Example file.txt"
grep -qx Hi "$dir/Target/Other.txt"
echo "Cross-window Wayland move passed"
