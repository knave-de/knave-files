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
    xvfb-run -a -s '-screen 0 1400x960x24' dbus-run-session -- bash scripts/test-history.sh --isolated
    exit
fi
export WINIT_X11_SCALE_FACTOR=1
mkdir "$HOME/Example"
"$KNAVE_FILES_SMOKE_BIN" "$HOME/Example" &
pid=$!
trap 'kill "$pid" || true' EXIT
w=$(timeout 20 xdotool search --sync --name 'Knave Files'|head -1)
xdotool windowfocus "$w"
sleep 2
for n in alpha beta gamma;do
xdotool key ctrl+n;sleep .35;xdotool key ctrl+a;xdotool type "$n";xdotool key Return;sleep .55
test -d "$HOME/Example/$n"
if [[ $n == beta ]];then xdotool key ctrl+z;sleep .5;fi
done
xdotool mousemove 70 456 click 1;sleep .7
xdotool mousemove 375 304 click 1;sleep .9
test -d "$HOME/Example/alpha"
test -d "$HOME/Example/beta"
test ! -e "$HOME/Example/gamma"
echo "Switched branches"
