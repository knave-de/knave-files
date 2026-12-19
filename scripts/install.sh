#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'USAGE'
Usage: scripts/install.sh [--user | --system]

Builds and installs knave-files, its desktop launcher, and application icon.
Defaults to --system. System installs request sudo for privileged file writes.
USAGE
}

mode=system
case "${1-}" in
    "") ;;
    --user) mode=user ;;
    --system) mode=system ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac
if (($# > 1)); then usage >&2; exit 2; fi

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
project_dir=$(cd -- "$script_dir/.." && pwd)

if [[ $mode == user ]]; then
    data_home=${XDG_DATA_HOME:-"$HOME/.local/share"}
    bin_dir=${XDG_BIN_HOME:-"$HOME/.local/bin"}
    app_dir="$data_home/applications"
    icon_dir="$data_home/icons/hicolor/scalable/apps"
else
    prefix=${PREFIX:-/usr/local}
    bin_dir="$prefix/bin"
    app_dir="$prefix/share/applications"
    icon_dir="$prefix/share/icons/hicolor/scalable/apps"
fi

cargo build --release --locked --manifest-path "$project_dir/Cargo.toml"
target_dir=$(cargo metadata --no-deps --format-version 1 --manifest-path "$project_dir/Cargo.toml" \
    | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')

privilege=()
if [[ $mode == system && $(id -u) -ne 0 ]]; then
    if ! command -v sudo >/dev/null 2>&1; then
        printf 'System installation needs root privileges, but sudo was not found. Run with sudo or use --user.\n' >&2
        exit 1
    fi
    sudo -v
    privilege=(sudo)
fi

"${privilege[@]}" install -Dm755 "$target_dir/release/knave-files" "$bin_dir/knave-files"
"${privilege[@]}" install -Dm644 "$project_dir/data/knave-files.desktop" "$app_dir/knave-files.desktop"
"${privilege[@]}" install -Dm644 "$project_dir/data/icons/knave-files.svg" "$icon_dir/knave-files.svg"

# Register the optional chooser without overriding the user's portal preferences.
share_dir=${app_dir%/applications}
service=org.freedesktop.impl.portal.desktop.knavefiles.service
service_file=$(mktemp)
trap 'rm -f "$service_file"' EXIT
python3 - "$project_dir/data/$service" "$bin_dir/knave-files" >"$service_file" <<'PYTHON'
import pathlib, shlex, sys
print(pathlib.Path(sys.argv[1]).read_text().replace("/usr/local/bin/knave-files", shlex.quote(sys.argv[2])), end="")
PYTHON
"${privilege[@]}" install -Dm644 "$service_file" "$share_dir/dbus-1/services/$service"
"${privilege[@]}" install -Dm644 "$project_dir/data/knavefiles.portal" "$share_dir/xdg-desktop-portal/portals/knavefiles.portal"

if command -v update-desktop-database >/dev/null 2>&1; then
    "${privilege[@]}" update-desktop-database "$app_dir" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1 && [[ $mode == system ]]; then
    "${privilege[@]}" gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" 2>/dev/null || true
fi
printf 'Installed knave-files (%s)\n  binary: %s\n  launcher: %s\n  icon: %s\n' "$mode" "$bin_dir/knave-files" "$app_dir/knave-files.desktop" "$icon_dir/knave-files.svg"
