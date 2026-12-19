#!/usr/bin/env bash
# Installs the prebuilt knave-files bundle. Never builds anything.
# Shipped as install.sh inside the release tarball. --uninstall reads no other
# bundle file, so the website installer can keep just install.sh and BUILDINFO
# for an offline uninstall.
set -euo pipefail

usage() {
    cat <<'USAGE'
Usage: ./install.sh [--user | --system] [--no-portal] [--uninstall]

Installs the precompiled knave-files binary, desktop launcher, icon and
FileChooser portal backend. Defaults to --user. --system installs below $PREFIX
(default /usr/local) and uses sudo only when a destination is not writable.
--no-portal skips the portal backend. --uninstall removes exactly the files
that installation writes for the selected mode, portal backend included.
USAGE
}

mode=user
portal=1
uninstall=0
while (($# > 0)); do
    case $1 in
        --user) mode=user ;;
        --system) mode=system ;;
        --no-portal) portal=0 ;;
        --uninstall) uninstall=1 ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
    shift
done

bundle_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)

if [[ $mode == user ]]; then
    share_dir=${XDG_DATA_HOME:-"$HOME/.local/share"}
    bin_dir=${XDG_BIN_HOME:-"$HOME/.local/bin"}
else
    prefix=${PREFIX:-/usr/local}
    share_dir="$prefix/share"
    bin_dir="$prefix/bin"
fi
app_dir="$share_dir/applications"
icon_dir="$share_dir/icons/hicolor/scalable/apps"

service=org.freedesktop.impl.portal.desktop.knavefiles.service
binary="$bin_dir/knave-files"
desktop_file="$app_dir/knave-files.desktop"
icon_file="$icon_dir/knave-files.svg"
service_file="$share_dir/dbus-1/services/$service"
portal_file="$share_dir/xdg-desktop-portal/portals/knavefiles.portal"

# Every file install writes, so uninstall removes exactly this set. The portal
# files are optional on install (--no-portal removes them instead).
core_targets=("$binary" "$desktop_file" "$icon_file")
portal_targets=("$service_file" "$portal_file")

privilege=()
run() { ${privilege[@]+"${privilege[@]}"} "$@"; }

writable_directory() {
    local destination=$1
    while [[ ! -e $destination ]]; do
        destination=$(dirname -- "$destination")
    done
    [[ -d $destination && -w $destination && -x $destination ]]
}

# Escalate only when a destination is not writable by the current user.
# Uninstall, and skipped portal files, only touch what already exists.
if [[ $mode == system && $(id -u) -ne 0 ]]; then
    for path in "${core_targets[@]}" "${portal_targets[@]}"; do
        if [[ ! -e $path ]]; then
            if ((uninstall)); then continue; fi
            if ((!portal)) && [[ $path == "$service_file" || $path == "$portal_file" ]]; then continue; fi
        fi
        if ! writable_directory "$(dirname -- "$path")"; then
            if ! command -v sudo >/dev/null 2>&1; then
                printf 'System installation needs root privileges, but sudo was not found. Run as root or use --user.\n' >&2
                exit 1
            fi
            sudo -v
            privilege=(sudo)
            break
        fi
    done
fi

refresh_caches() {
    if command -v update-desktop-database >/dev/null 2>&1 && [[ -d $app_dir ]]; then
        run update-desktop-database "$app_dir" || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1 && [[ $mode == system && -d $share_dir/icons/hicolor ]]; then
        run gtk-update-icon-cache -q -t "$share_dir/icons/hicolor" 2>/dev/null || true
    fi
}

if [[ $uninstall -eq 1 ]]; then
    for path in "${core_targets[@]}" "${portal_targets[@]}"; do
        run rm -f -- "$path"
        printf 'Removed %s\n' "$path"
    done
    refresh_caches
    exit 0
fi

run install -Dm755 "$bundle_dir/knave-files" "$binary"
run install -Dm644 "$bundle_dir/data/knave-files.desktop" "$desktop_file"
run install -Dm644 "$bundle_dir/data/icons/knave-files.svg" "$icon_file"

# Register the FileChooser backend. Knave routes FileChooser to knavefiles by
# default, so installing it opts in unless --no-portal or a user portals.conf
# overrides that.
if ((portal)); then
    rendered=$(mktemp)
    trap 'rm -f "$rendered"' EXIT
    python3 - "$bundle_dir/data/$service" "$binary" >"$rendered" <<'PYTHON'
import pathlib, shlex, sys
print(pathlib.Path(sys.argv[1]).read_text().replace("/usr/local/bin/knave-files", shlex.quote(sys.argv[2])), end="")
PYTHON
    run install -Dm644 "$rendered" "$service_file"
    run install -Dm644 "$bundle_dir/data/knavefiles.portal" "$portal_file"
else
    run rm -f -- "${portal_targets[@]}"
fi

refresh_caches
printf 'Installed knave-files (%s)\n  binary: %s\n  launcher: %s\n  icon: %s\n' \
    "$mode" "$binary" "$desktop_file" "$icon_file"
if ((portal)); then
    printf '  portal: %s\n' "$portal_file"
fi
