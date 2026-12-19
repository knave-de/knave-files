#!/usr/bin/env bash
# Run the chooser over D-Bus in an isolated graphical session.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1-} != --isolated ]]; then
    cargo build --locked
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    cp "${CARGO_TARGET_DIR:-target}/debug/knave-files" "$tmp/files"
    export HOME="$tmp/home" XDG_RUNTIME_DIR="$tmp" XDG_STATE_HOME="$tmp/state" XDG_DATA_HOME="$tmp/data"
    mkdir "$HOME"
    unset WAYLAND_DISPLAY KNAVE_SOCKET KNAVE_SESSION
    xvfb-run -a -s '-screen 0 1400x960x24' dbus-run-session -- bash scripts/test-portal.sh --isolated
    exit
fi
export WINIT_X11_SCALE_FACTOR=1
touch "$HOME/a file" "$HOME/visible.png" "$HOME/sample.txt"
"$XDG_RUNTIME_DIR/files" --portal &
pid=$!
"$XDG_RUNTIME_DIR/files" "$HOME" &
caller=$!
trap 'kill "$pid" "$caller" 2>/dev/null || true' EXIT
caller_window=$(timeout 35 xdotool search --sync --name 'Knave Files' | head -1)
printf -v parent_id '0x%x' "$caller_window"
bus=org.freedesktop.impl.portal.desktop.knavefiles
gdbus wait --session --timeout 10 "$bus"
for scenario in ${SCENARIOS:-SaveFiles OpenFile SaveFile ChangeFilter PlainOpen Choices}; do
    method=$scenario
    if [[ $scenario == ChangeFilter || $scenario == Choices || $scenario == PlainOpen ]]; then method=OpenFile; fi
    options=(0)
    case "$method" in
        SaveFiles) options=(1 files aay 2 4 97 98 99 0 4 100 101 102 0);;
        SaveFile) options=(2 current_name s out.txt filters 'a(sa(us))' 1 Text 1 0 '*.txt');;
        OpenFile) options=(3 filters 'a(sa(us))' 2 Text 1 0 '*.txt' Images 1 1 image/png current_filter '(sa(us))' Images 1 1 image/png accept_label s _Import);;
    esac
    if [[ $scenario == PlainOpen ]]; then options=(0); fi
    if [[ $scenario == Choices ]]; then
        options=(1 choices 'a(ssa(ss)s)' 2 shared "Open read-only" 0 false format "Document format" 2 plain "Plain text" rich "Rich text" plain)
    fi
    parent="x11:$parent_id"
    case "$scenario" in
        PlainOpen) parent="";;
        SaveFiles) options=(2 files aay 2 4 97 98 99 0 4 100 101 102 0 modal b false);;
        ChangeFilter) parent="x11:0xffffffff";;
    esac
    busctl --user --timeout=60s call "$bus" /org/freedesktop/portal/desktop org.freedesktop.impl.portal.FileChooser \
        "$method" 'osssa{sv}' "/org/freedesktop/portal/desktop/request/test/$method" \
        test.app "$parent" "Test $method" "${options[@]}" >"$HOME/.response" &
    request=$!
    window=$(timeout 45 xdotool search --sync --name "Test $method" | head -1)
    xdotool windowfocus "$window"
    sleep 3
    properties=$(xprop -id "$window" WM_TRANSIENT_FOR _NET_WM_WINDOW_TYPE _NET_WM_STATE)
    if [[ $scenario == PlainOpen || $scenario == ChangeFilter ]]; then
        if grep -q 'window id #' <<<"$properties"; then exit 1; fi
    else
        grep -Fq "window id # $parent_id" <<<"$properties"
        grep -Fq _NET_WM_WINDOW_TYPE_DIALOG <<<"$properties"
        if [[ $scenario == SaveFiles ]]; then
            if grep -Fq _NET_WM_STATE_MODAL <<<"$properties"; then exit 1; fi
        else
            grep -Fq _NET_WM_STATE_MODAL <<<"$properties"
        fi
    fi
    if [[ $scenario == Choices ]]; then
        if [[ -n ${CAPTURE:-} ]]; then import -window "$window" "$CAPTURE/before.png"; fi
        xdotool mousemove 30 498 click 1
        sleep .3
        xdotool mousemove 860 540 click 1
        sleep .3
        xdotool key End Return
        sleep .4
        if [[ -n ${CAPTURE:-} ]]; then import -window "$window" "$CAPTURE/after.png"; fi
    fi
    if [[ $scenario == ChangeFilter ]]; then
        xdotool mousemove 680 592 click 1
        sleep .4
        xdotool key Home Return
        sleep .4
    fi
    if [[ $method == OpenFile ]]; then
        xdotool key Right
        sleep .3
        xdotool key Return
    else
        xdotool mousemove 935 592 click 1
    fi
    wait "$request"
    grep -F 'ua{sv} 0' "$HOME/.response"
    case "$scenario" in
        ChangeFilter) grep -q '/sample.txt"' "$HOME/.response"; grep -q '"current_filter" (sa(us)) "Text"' "$HOME/.response";;
        Choices) grep -q '"choices" a(ss) 2 "shared" "true" "format" "rich"' "$HOME/.response";;
        PlainOpen) grep -q '/a%20file"' "$HOME/.response";;
        SaveFiles) grep -q '/abc"' "$HOME/.response"; grep -q '/def"' "$HOME/.response";;
        OpenFile) grep -q '/visible.png"' "$HOME/.response"; grep -q '"current_filter" (sa(us)) "Images"' "$HOME/.response";;
        SaveFile) grep -q '/out.txt"' "$HOME/.response"; grep -q '"current_filter" (sa(us)) "Text"' "$HOME/.response";;
    esac
done
