#!/usr/bin/env bash
# Release packaging smoke test: build, package with a dummy tag, verify the
# checksum and BUILDINFO, install into throwaway HOME/XDG/PREFIX directories,
# then uninstall from a directory holding only install.sh and BUILDINFO (what
# the website installer keeps for offline uninstall). Never touches the real
# user session or ~/.local.
set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
project_dir=$(cd -- "$script_dir/.." && pwd)
cd "$project_dir"

name=knave-files
# Files install writes, relative to $HOME (--user) and to $PREFIX (--system).
user_files=(
    .local/bin/knave-files
    .local/share/applications/knave-files.desktop
    .local/share/icons/hicolor/scalable/apps/knave-files.svg
    .local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.knavefiles.service
    .local/share/xdg-desktop-portal/portals/knavefiles.portal
)
system_files=(
    bin/knave-files
    share/applications/knave-files.desktop
    share/icons/hicolor/scalable/apps/knave-files.svg
    share/dbus-1/services/org.freedesktop.impl.portal.desktop.knavefiles.service
    share/xdg-desktop-portal/portals/knavefiles.portal
)

tag=v0.0.0-ci
stem=$name-$tag-linux-x86_64
work=$(mktemp -d)
trap 'rm -rf -- "$work" dist "$stem.tar.gz" SHA256SUMS.txt' EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

cargo build --release --locked
bash scripts/package-release.sh "$tag"
sha256sum -c SHA256SUMS.txt
tar -C "$work" -xzf "$stem.tar.gz"
bundle=$work/$stem

# BUILDINFO: exactly these keys, in this order, none empty.
expected_keys=(name version tag commit knave_core knave_ui target distro distro_version)
mapfile -t actual_keys < <(cut -d= -f1 "$bundle/BUILDINFO")
[[ ${actual_keys[*]} == "${expected_keys[*]}" ]] || fail "BUILDINFO keys are '${actual_keys[*]}'"
for key in "${expected_keys[@]}"; do
    grep -q "^$key=." "$bundle/BUILDINFO" || fail "BUILDINFO lacks a value for $key"
done
package_version=$(python3 -I -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')
grep -qx "name=$name" "$bundle/BUILDINFO" || fail "BUILDINFO name mismatch"
grep -qx "version=$package_version" "$bundle/BUILDINFO" || fail "BUILDINFO version mismatch"
grep -qx "tag=$tag" "$bundle/BUILDINFO" || fail "BUILDINFO tag mismatch"
grep -qx "commit=$(git rev-parse HEAD)" "$bundle/BUILDINFO" || fail "BUILDINFO commit mismatch"
grep -qE '^knave_core=(none|v[0-9][^ ]*|[0-9a-f]{40})$' "$bundle/BUILDINFO" || fail "BUILDINFO knave_core is malformed"
grep -qx 'target=x86_64-unknown-linux-gnu' "$bundle/BUILDINFO" || fail "BUILDINFO target mismatch"
grep -qx 'distro=any' "$bundle/BUILDINFO" || fail "BUILDINFO distro mismatch"
grep -qx 'distro_version=any' "$bundle/BUILDINFO" || fail "BUILDINFO distro_version mismatch"

# The coordinated nightly overrides what BUILDINFO records and names the
# archive after its own tag; invalid overrides must be refused.
nightly_tag=v0.0.0-nightly.20260101.1
nightly_stem="$name"-$nightly_tag-linux-x86_64
trap 'rm -rf -- "$work" dist "$stem.tar.gz" "$nightly_stem.tar.gz" SHA256SUMS.txt' EXIT
KNAVE_RELEASE_VERSION=0.0.0-nightly.20260101.1 KNAVE_RELEASE_TAG=nightly KNAVE_CORE=$nightly_tag \
    bash scripts/package-release.sh "$nightly_tag"
tar -C "$work" -xzf "$nightly_stem.tar.gz"
for line in version=0.0.0-nightly.20260101.1 tag=nightly "knave_core=$nightly_tag"; do
    grep -qx "$line" "$work/$nightly_stem/BUILDINFO" || fail "BUILDINFO override $line missing"
done
if KNAVE_RELEASE_TAG='not valid' bash scripts/package-release.sh "$tag" 2>/dev/null; then
    fail "an invalid KNAVE_RELEASE_TAG override should be refused"
fi

# Everything below runs with every install root redirected into $work.
home=$work/home
prefix=$work/prefix
mkdir -p "$home" "$prefix"
user_env=("HOME=$home" "XDG_DATA_HOME=$home/.local/share" "XDG_BIN_HOME=$home/.local/bin" "XDG_CONFIG_HOME=$home/.config")
system_env=("HOME=$home" "PREFIX=$prefix" "SYSCONFDIR=$prefix/etc")

# Lists installed files, ignoring the caches update-desktop-database and
# gtk-update-icon-cache regenerate.
tree_files() {
    (cd -- "$1" && find . -type f ! -name mimeinfo.cache ! -name intent.cache ! -name icon-theme.cache | sed 's|^\./||' | sort)
}

assert_tree() {
    local root=$1 label=$2 expected actual
    shift 2
    expected=$(printf '%s\n' "$@" | sort)
    actual=$(tree_files "$root")
    [[ $actual == "$expected" ]] || fail "$label installed files differ:"$'\n'"expected:"$'\n'"$expected"$'\n'"actual:"$'\n'"$actual"
}

assert_empty() {
    local leftover
    leftover=$(tree_files "$1")
    [[ -z $leftover ]] || fail "$2 left files behind:"$'\n'"$leftover"
}

# Offline uninstall: only install.sh and BUILDINFO, as the website installer keeps.
offline=$work/offline
mkdir -p "$offline"
cp "$bundle/install.sh" "$bundle/BUILDINFO" "$offline/"

set +e
env "${user_env[@]}" "$bundle/install.sh" --not-a-flag >/dev/null 2>&1
status=$?
set -e
[[ $status -eq 2 ]] || fail "unknown flag exited $status, expected 2"

env "${user_env[@]}" "$bundle/install.sh" --user
assert_tree "$home" "--user" "${user_files[@]}"
[[ -x $home/.local/bin/$name ]] || fail "installed binary is not executable"
grep -qxF "Exec=$home/.local/bin/knave-files --portal" \
    "$home/.local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.knavefiles.service" ||
    fail "D-Bus service lacks the installed binary path"
env "${user_env[@]}" "$offline/install.sh" --user --uninstall
assert_empty "$home" "--user --uninstall"

env "${system_env[@]}" "$bundle/install.sh" --system
assert_tree "$prefix" "--system" "${system_files[@]}"
env "${system_env[@]}" "$offline/install.sh" --system --uninstall
assert_empty "$prefix" "--system --uninstall"

# --no-portal installs the app without registering the FileChooser backend.
env "${user_env[@]}" "$bundle/install.sh" --user --no-portal
assert_tree "$home" "--user --no-portal" "${user_files[@]:0:3}"
env "${user_env[@]}" "$offline/install.sh" --user --uninstall
assert_empty "$home" "--no-portal --uninstall"

printf 'Release package smoke test passed (%s)\n' "$stem"
